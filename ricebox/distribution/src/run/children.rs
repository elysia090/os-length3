//! A single-threaded owner waits on its own signals, its two named children and, during startup, the
//! console handoff. No handler can race an already-completed status check and the ensuing sleep.
use std::{io, mem, ptr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus};

const SIGNALS: [i32; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGTERM, libc::SIGCHLD];
fn checked(rc: i32) -> io::Result<i32> { if rc < 0 { Err(io::Error::last_os_error()) } else { Ok(rc) } }
fn code(s: ExitStatus) -> i32 { s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0)) }

pub(super) struct Signals {
    fd: OwnedFd,
    before: libc::sigset_t,
    actions: Vec<(i32, libc::sigaction)>,
}
impl Signals {
    pub(super) fn new() -> io::Result<Self> {
        // SAFETY: all signal sets, actions and fd outputs below have live storage. Called by a
        // single-threaded owner (not from a process's arbitrary worker thread).
        unsafe {
            let mut set = mem::zeroed();
            checked(libc::sigemptyset(&mut set))?;
            for s in SIGNALS { checked(libc::sigaddset(&mut set, s))?; }
            let fd = checked(libc::signalfd(-1, &set, libc::SFD_NONBLOCK | libc::SFD_CLOEXEC))?;
            let fd = OwnedFd::from_raw_fd(fd);
            let mut before = mem::zeroed();
            checked(libc::sigprocmask(libc::SIG_BLOCK, &set, &mut before))?;
            let mut this = Self { fd, before, actions: Vec::with_capacity(SIGNALS.len()) };
            // In particular an inherited SIGCHLD=SIG_IGN must not make our children autoreap.
            let mut default: libc::sigaction = mem::zeroed();
            default.sa_sigaction = libc::SIG_DFL;
            checked(libc::sigemptyset(&mut default.sa_mask))?;
            for s in SIGNALS {
                let mut old = mem::zeroed();
                checked(libc::sigaction(s, &default, &mut old))?;
                this.actions.push((s, old));
            }
            Ok(this)
        }
    }

    pub(super) fn spawn(&self, cmd: &mut Command, end: i32) -> io::Result<Peer> {
        let before = self.before;
        let owner = std::process::id() as libc::pid_t;
        // SAFETY: between fork and exec only these async-signal-safe Linux calls are made.
        unsafe { cmd.pre_exec(move || {
            checked(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL))?;
            if libc::getppid() != owner { libc::_exit(1); }
            checked(libc::sigprocmask(libc::SIG_SETMASK, &before, ptr::null_mut()))?;
            Ok(())
        }); }
        Ok(Peer { child: cmd.spawn()?, end })
    }

    // An unread signal stays pending even if it arrived before poll. Only one record is needed per
    // turn; standard signals can coalesce, so the caller checks each named child's actual status.
    fn next(&self, fd: RawFd, timeout: i32) -> io::Result<(bool, Option<i32>)> {
        let mut fds = [
            libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
        ];
        loop {
            // SAFETY: the array is writable for exactly its declared length.
            let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout) };
            if rc < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted { continue; }
            checked(rc)?;
            if fds.iter().any(|f| f.revents & libc::POLLNVAL != 0) { return Err(io::Error::from_raw_os_error(libc::EBADF)); }
            let ready = fds[1].revents != 0;
            if fds[0].revents == 0 { return Ok((ready, None)); }
            // SAFETY: reads at most one complete signalfd record into an initialized struct.
            let mut info: libc::signalfd_siginfo = unsafe { mem::zeroed() };
            let n = unsafe { libc::read(self.fd.as_raw_fd(), (&mut info as *mut libc::signalfd_siginfo).cast(), mem::size_of_val(&info)) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) { continue; }
                return Err(e);
            }
            if n as usize != mem::size_of_val(&info) { return Err(io::Error::other("short owner signal record")); }
            return Ok((ready, Some(info.ssi_signo as i32)));
        }
    }

    /// None means the descriptor can be read now. If the box already exited, prefer its available
    /// last handoff before returning its cached exit status. An explicit stop cancels even startup.
    pub(super) fn readable(&self, fd: RawFd, guest: &mut Peer) -> io::Result<Option<i32>> {
        loop {
            let done = guest.status()?;
            let (ready, signal) = self.next(fd, if done.is_some() { 0 } else { -1 })?;
            if let Some(sig @ (libc::SIGHUP | libc::SIGTERM)) = signal { return Ok(Some(128 + sig)); }
            if ready { return Ok(None); }
            if done.is_some() { return Ok(done); }
        }
    }

    /// Normal completion drains the holder and returns the guest status. Explicit cancellation is
    /// different: stop the guest, and ask the real holder to restore its tty even if nobody drains it.
    pub(super) fn wait(&self, guest: &mut Peer, mut holder: Option<&mut Peer>, shell: bool,
        interrupt_guest: impl Fn(u32)) -> io::Result<i32> {
        let mut cancelled = None;
        loop {
            let g = guest.status()?;
            let h = match holder.as_deref_mut() { Some(h) => h.status()?, None => Some(0) };
            if let (Some(status), Some(_)) = (g, h) { return Ok(cancelled.unwrap_or(status)); }
            if g.is_none() && h.is_some_and(|s| s != 0) && cancelled.is_none() {
                cancelled = h.map(|s| 128 + (s - 128).max(1)); // A failed terminal already ended the box, as before.
                guest.stop()?;
            }
            match self.next(-1, -1)?.1 {
                None | Some(libc::SIGCHLD) => {}
                Some(libc::SIGINT) if shell => {
                    if holder.is_none() && g.is_none() { interrupt_guest(guest.id()); }
                }
                Some(sig) => {
                    cancelled.get_or_insert(128 + sig);
                    guest.stop()?;
                    if let Some(h) = holder.as_deref_mut() { h.stop()?; }
                }
            }
        }
    }
}
impl Drop for Signals {
    fn drop(&mut self) {
        // SAFETY: reinstall the original dispositions while the set is still blocked, then its mask.
        unsafe {
            for (s, old) in &self.actions { libc::sigaction(*s, old, ptr::null_mut()); }
            libc::sigprocmask(libc::SIG_SETMASK, &self.before, ptr::null_mut());
        }
    }
}

pub(super) struct Peer { child: Child, end: i32 }
impl Peer {
    pub(super) fn id(&self) -> u32 { self.child.id() }
    fn status(&mut self) -> io::Result<Option<i32>> { Ok(self.child.try_wait()?.map(code)) }
    fn stop(&mut self) -> io::Result<()> {
        if self.status()?.is_some() { return Ok(()); }
        // SAFETY: the PID is our own live or unreaped child; this owner alone reaps it.
        let rc = unsafe { libc::kill(self.child.id() as libc::pid_t, self.end) };
        if rc < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) { return Ok(()); }
        checked(rc).map(|_| ())
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        // All early exits, including failed fd transfer or holder spawn, release exactly the owned
        // children. Child caches a collected status; we never signal a PID after it can be reused.
        let _ = self.stop();
        let _ = self.child.wait();
    }
}
