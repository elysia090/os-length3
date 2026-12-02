//! Each native Prompt owns one nonblocking input pipe and one ordered queue. The registry
//! only lends an Arc; neither pipe readiness nor process reaping happens under that lock.
use std::collections::VecDeque;
use std::io::{self, Write};
use std::mem::size_of;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::process::{Child, ChildStdin, ExitStatus};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

pub(super) const INPUT_BYTES: usize = 1 << 20;
pub(super) const INPUT_ITEMS: usize = 128;
const WRITE_BYTES: usize = 16 << 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Refused {
    TooLarge,
    Full,
    Interrupted,
    Ended,
    Write(String),
}

pub(super) type Answer = Result<(), (Refused, usize)>;
type Done = Box<dyn FnOnce(Answer) + Send>;

struct Input {
    bytes: Vec<u8>,
    written: usize,
    done: Done,
}

#[derive(Default)]
struct Queue {
    items: VecDeque<Input>,
    bytes: usize,
    // The first n requests (including a partially written head) were present at Ctrl-C.
    interrupted: usize,
    ended: Option<Refused>,
}

impl Queue {
    fn finish(&mut self, why: Option<Refused>) -> Option<Step> {
        let Input { bytes, written, done } = self.items.pop_front()?;
        self.bytes -= bytes.len();
        self.interrupted = self.interrupted.saturating_sub(1);
        drop(bytes);
        Some(Step::Done(done, why.map_or(Ok(()), |e| Err((e, written)))))
    }

    fn write(&mut self, stdin: &mut ChildStdin) -> Step {
        if let Some(why) = self.ended.clone() {
            return self.finish(Some(why)).unwrap_or(Step::End);
        }
        if self.interrupted != 0 {
            return self.finish(Some(Refused::Interrupted)).expect("interrupted request is queued");
        }
        let Some(input) = self.items.front_mut() else { return Step::Wait(false) };
        let at = input.written;
        let end = input.bytes.len().min(at + WRITE_BYTES);
        if at != end {
            // Cancel and a nonblocking write are ordered by this short, per-owner lock.
            // Partial writes only advance the head; no readiness wait or reply holds the lock.
            match stdin.write(&input.bytes[at..end]) {
                Ok(0) => return Step::Fail(io::Error::from(io::ErrorKind::WriteZero)),
                Ok(n) => input.written += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => return Step::Again,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Step::Wait(true),
                Err(e) => return Step::Fail(e),
            }
        }
        if input.written == input.bytes.len() { self.finish(None).expect("written request is queued") }
        else { Step::Again }
    }
}

enum Step {
    End,
    Again,
    Wait(bool),
    Fail(io::Error),
    Done(Done, Answer),
}

pub(super) struct Owner {
    pid: u32,
    // The numeric PID is for read-only /proc facts; never signal it once reaping can race.
    identity: OwnedFd,
    wake: OwnedFd,
    queue: Mutex<Queue>,
}

// The stdout reader alone reaps. An input failure doesn't release the registry or fake an exit.
pub(super) struct Reaper {
    owner: Arc<Owner>,
    child: Child,
    writer: Option<JoinHandle<()>>,
}

fn fd(n: libc::c_long) -> io::Result<OwnedFd> {
    if n < 0 { Err(io::Error::last_os_error()) }
    // SAFETY: both callers pass a freshly returned descriptor.
    else { Ok(unsafe { OwnedFd::from_raw_fd(n as RawFd) }) }
}

pub(super) fn nonblocking(fd: RawFd) -> io::Result<()> {
    // SAFETY: the descriptor outlives this call. The pipe's other end has its own open file description.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn poll(fds: &mut [libc::pollfd], timeout: i32) -> io::Result<()> {
    loop {
        // SAFETY: poll mutates only these live records, and their owners outlive the call.
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if rc >= 0 { return Ok(()) }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted { return Err(e) }
    }
}

impl Owner {
    pub(super) fn start(mut child: Child) -> io::Result<(Arc<Self>, Reaper)> {
        let prepare = (|| {
            let stdin = child.stdin.take().ok_or_else(|| io::Error::other("Prompt stdin was not piped"))?;
            nonblocking(stdin.as_raw_fd())?;
            let pid = child.id();
            // SAFETY: this Child has not been reaped; the descriptor is tied to that process's identity.
            let identity = fd(unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0u32) })?;
            // SAFETY: these are the Linux eventfd flags; fd takes sole ownership on success.
            let wake = fd(unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) }.into())?;
            let owner = Arc::new(Self { pid, identity, wake, queue: Mutex::default() });
            let run = owner.clone();
            let writer = thread::Builder::new().name("prompt-input".into()).spawn(move || run.run(stdin))?;
            Ok((owner, writer))
        })();
        match prepare {
            Ok((owner, writer)) => Ok((owner.clone(), Reaper { owner, child, writer: Some(writer) })),
            Err(e) => { let _ = child.kill(); let _ = child.wait(); Err(e) }
        }
    }

    pub(super) fn admit(&self, bytes: Vec<u8>, done: impl FnOnce(Answer) + Send + 'static) -> Result<(), Refused> {
        if bytes.len() > INPUT_BYTES { return Err(Refused::TooLarge) }
        let wake = {
            let mut q = self.queue.lock().unwrap();
            if let Some(end) = &q.ended { return Err(end.clone()) }
            if q.items.len() == INPUT_ITEMS || bytes.len() > INPUT_BYTES - q.bytes { return Err(Refused::Full) }
            let wake = q.items.is_empty();
            q.bytes += bytes.len();
            q.items.push_back(Input { bytes, written: 0, done: Box::new(done) });
            wake
        };
        if wake { self.notify() }
        Ok(())
    }

    fn alive(&self) -> bool {
        let mut p = [libc::pollfd { fd: self.identity.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        poll(&mut p, 0).is_ok() && p[0].revents == 0
    }

    pub(super) fn observe<T>(&self, f: impl FnOnce(u32) -> T) -> Option<T> {
        if !self.alive() { return None }
        let found = f(self.pid);
        self.alive().then_some(found)
    }

    pub(super) fn interrupt(&self) -> io::Result<()> {
        let result = {
            let mut q = self.queue.lock().unwrap();
            // Ordered against write and admission, never against a blocked stdio operation.
            let signalled = self.signal(libc::SIGINT);
            if signalled.is_ok() { q.interrupted = q.items.len(); }
            signalled
        };
        self.notify();
        result
    }

    pub(super) fn stop<T>(&self, before: impl FnOnce() -> T) -> io::Result<T> {
        self.close_input(Refused::Ended);
        let info = before();
        match self.signal(libc::SIGKILL) {
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok(info),
            r => r.map(|()| info),
        }
    }

    fn signal(&self, sig: i32) -> io::Result<()> {
        // SAFETY: signal only the process represented by this owned pidfd, with no siginfo.
        let rc = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, self.identity.as_raw_fd(), sig, std::ptr::null::<libc::siginfo_t>(), 0u32) };
        if rc < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    fn close_input(&self, why: Refused) {
        self.queue.lock().unwrap().ended.get_or_insert(why);
        self.notify();
    }

    fn notify(&self) {
        let one = 1u64;
        loop {
            // SAFETY: eventfd accepts one initialized u64. It cannot block (EAGAIN already represents a wake).
            let n = unsafe { libc::write(self.wake.as_raw_fd(), (&one as *const u64).cast(), size_of::<u64>()) };
            if n >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted { return }
        }
    }

    fn await_input(&self, fd: RawFd) -> io::Result<bool> {
        let mut p = [
            libc::pollfd { fd: self.wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: self.identity.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd, events: libc::POLLOUT, revents: 0 },
        ];
        poll(&mut p, -1)?;
        if p[0].revents != 0 {
            let mut count = 0u64;
            // SAFETY: only the input writer drains its eventfd, into a live u64.
            unsafe { libc::read(self.wake.as_raw_fd(), (&mut count as *mut u64).cast(), size_of::<u64>()); }
        }
        Ok(p[1].revents == 0)
    }

    fn run(&self, mut stdin: ChildStdin) {
        loop {
            let step = self.queue.lock().unwrap().write(&mut stdin);
            match step {
                Step::End => break,
                Step::Again => (),
                Step::Done(done, answer) => done(answer),
                Step::Fail(e) => self.close_input(Refused::Write(e.to_string())),
                Step::Wait(on_pipe) => match self.await_input(if on_pipe { stdin.as_raw_fd() } else { -1 }) {
                    Ok(true) => (),
                    Ok(false) => self.close_input(Refused::Ended),
                    Err(e) => self.close_input(Refused::Write(e.to_string())),
                },
            }
        }
    }
}

impl Reaper {
    pub(super) fn identity(&self) -> BorrowedFd<'_> { self.owner.identity.as_fd() }

    pub(super) fn wait(mut self) -> io::Result<ExitStatus> {
        let status = self.child.wait()?;
        self.finish();
        Ok(status)
    }

    fn finish(&mut self) {
        self.owner.close_input(Refused::Ended);
        if let Some(writer) = self.writer.take() { let _ = writer.join(); }
    }
}

impl Drop for Reaper {
    fn drop(&mut self) {
        if self.writer.is_none() { return }
        let _ = self.owner.stop(|| ());
        let _ = self.child.wait();
        self.finish();
    }
}
