//! A root run in a box on this machine: its bundle written (bundle.rs), `muk run` on it, and at a terminal the other
//! end of the terminal muk made handed to `prompt attach`. Nothing here makes a box: no namespace, no mount, no
//! filter (muk's, all of it: ricebox/muk). What is here is how the root is started and what a signal to the one who
//! started it means.
//!
//!   at a terminal, the shell      a terminal of the box's own (muk makes it; `prompt attach` holds its other end):
//!                                 Ctrl-C is a byte typed there
//!   the shell, no terminal        the descriptors it was started with (pipes); an interrupt (SIGINT to this
//!                                 process) is sent to what runs in the box, as a terminal sends it
//!   a command                     the descriptors it was started with; interrupted, its box ends
//!
//! The box's process is the first of its pid namespace: every process in it ends with it (the kernel's), and it ends
//! with muk, which ends with this process (its parent's end is its own: PDEATHSIG).
//!
//! Called by a process with one thread, which waits for its named guest and terminal holder.

// Unsafe is confined to Linux descriptor and signal boundaries.
#![allow(unsafe_code)]

use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

mod children;
use children::{Peer, Signals};

use crate::bundle::{self, Bind, Lent, Run, Told};
use crate::prompt_shell::{self, Shell};

/// What the box starts with on standard input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Inherit,
    Eof,
}

/// A box to run.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The root, and whether the box writes it (a root that is the box's own).
    pub root: &'a Path,
    pub written: bool,
    /// It is another distribution's (Ubuntu, Debian): its shell is as that distribution sets it up.
    pub other: bool,
    /// What else of the host's is lent, in the order it is mounted.
    pub binds: &'a [Bind],
    /// Share the host's network; otherwise the box has none but its loopback.
    pub network: bool,
    /// What to run; none, the root's shell.
    pub cmd: &'a [String],
    pub input: Input,
    /// Where it starts, inside, and the box's name for itself.
    pub cwd: &'a str,
    pub hostname: &'a str,
    /// What it is told besides, in its environment: added to what every box runs with, never over it.
    pub more: &'a [(String, String)],
    /// The bundle's directory: made here, and gone when the box has ended.
    pub dir: &'a Path,
    /// What muk calls the box.
    pub id: &'a str,
}

fn said(what: impl std::fmt::Display) -> impl FnOnce(io::Error) -> io::Error {
    move |e| io::Error::new(e.kind(), format!("{what}: {e}"))
}

/// A program a box is started with, found beside the one running (installed together) unless named (`named`, in the
/// environment); in a build made to work on, the one made with it (build.rs).
fn beside(name: &str, named: &str, built: Option<&str>) -> io::Result<PathBuf> {
    if let Some(p) = std::env::var_os(named) { return Ok(p.into()); }
    let here = std::env::current_exe()?.with_file_name(name);
    if here.is_file() { return Ok(here); }
    if cfg!(debug_assertions) { if let Some(b) = built.filter(|b| Path::new(b).is_file()) { return Ok(b.into()); } }
    Err(io::Error::new(io::ErrorKind::NotFound, format!("{name} is not there ({})", here.display())))
}

/// muk, the one maker of a box.
pub fn muk() -> io::Result<PathBuf> {
    beside("muk", "RICEBOX_MUK", option_env!("RICEBOX_BUILT_MUK"))
}

/// prompt, which holds the other end of a box's terminal.
fn attach() -> io::Result<PathBuf> {
    beside("prompt", "RICEBOX_PROMPT", option_env!("RICEBOX_BUILT_PROMPT"))
}

/// The host's time zone by its name: TZ where it names one, else the zone /etc/localtime is (a link into a
/// zoneinfo directory). Only a plain name passes (bundle.rs); none, and the box keeps UTC.
fn zone() -> Option<String> {
    std::env::var("TZ").ok().map(|t| t.trim_start_matches(':').to_string()).filter(|t| !t.is_empty()).or_else(|| {
        let at = std::fs::read_link("/etc/localtime").ok()?;
        Some(at.to_str()?.split_once("zoneinfo/")?.1.to_string())
    })
}

/// Whether this process is at a terminal, both ways.
fn at_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// A path inside with `.` and `..` worked out (never above /).
fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for c in p.components() {
        match c {
            std::path::Component::Normal(x) => out.push(x),
            std::path::Component::ParentDir => { out.pop(); }
            _ => {}
        }
    }
    out
}

/// Where the root looks for the resolver's file: its own /etc/resolv.conf, or where that links into /run (Ubuntu's),
/// which is the box's. None where it has neither.
fn resolver_inside(root: &Path) -> Option<String> {
    let at = root.join("etc/resolv.conf");
    let m = std::fs::symlink_metadata(&at).ok()?;
    if m.file_type().is_symlink() {
        let to = std::fs::read_link(&at).ok()?;
        let inside = clean(&if to.is_absolute() { to } else { Path::new("/etc").join(to) });
        return inside.starts_with("/run").then(|| inside.to_string_lossy().into_owned());
    }
    m.is_file().then(|| "/etc/resolv.conf".to_string())
}

enum Console { Terminal(OwnedFd), Ended(i32) }

/// Wait for the console handoff without losing a concurrent owner stop or an already-ended guest.
fn terminal_from(listener: &std::os::unix::net::UnixListener, guest: &mut Peer, signals: &Signals) -> io::Result<Console> {
    use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags};
    listener.set_nonblocking(true)?;
    let stream = loop {
        if let Some(status) = signals.readable(listener.as_raw_fd(), guest)? { return Ok(Console::Ended(status)); }
        match rustix::net::accept(listener) {
            Ok(s) => break s,
            Err(rustix::io::Errno::INTR | rustix::io::Errno::AGAIN) => continue,
            Err(e) => return Err(e.into()),
        }
    };
    let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut name = [0u8; 64];
    loop {
        if let Some(status) = signals.readable(stream.as_raw_fd(), guest)? { return Ok(Console::Ended(status)); }
        match rustix::net::recvmsg(&stream, &mut [io::IoSliceMut::new(&mut name)], &mut control, RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT) {
            Err(rustix::io::Errno::INTR | rustix::io::Errno::AGAIN) => continue,
            Err(e) => return Err(e.into()),
            Ok(_) => break,
        }
    }
    for m in control.drain() {
        if let RecvAncillaryMessage::ScmRights(fds) = m { if let Some(fd) = fds.into_iter().next() { return Ok(Console::Terminal(fd)); } }
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "console handoff contained no terminal descriptor"))
}

/// A file or a directory that goes when this does.
struct Gone(PathBuf);
impl Drop for Gone {
    fn drop(&mut self) {
        if self.0.is_dir() { let _ = std::fs::remove_dir_all(&self.0); } else { let _ = std::fs::remove_file(&self.0); }
    }
}

/// The processes of the box `muk` runs, by their numbers on the host: every one in the pid namespace of the box's
/// first process (muk's one child).
fn in_box(muk: u32) -> Vec<u32> {
    let ns = |pid: u32| { use std::os::unix::fs::MetadataExt; std::fs::metadata(format!("/proc/{pid}/ns/pid")).ok().map(|m| m.ino()) };
    let first = std::fs::read_to_string(format!("/proc/{muk}/task/{muk}/children")).ok().and_then(|t| t.split_whitespace().next()?.parse::<u32>().ok());
    let Some(its) = first.and_then(ns) else { return Vec::new() };
    if Some(its) == ns(muk) { return Vec::new(); }
    std::fs::read_dir("/proc").into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()).filter(|&pid| ns(pid) == Some(its)).collect()
}

/// A pipe-mode shell's interrupt reaches the running guest commands; a terminal sends its own key.
fn interrupt_guest(muk: u32) {
    for pid in in_box(muk) {
        // SAFETY: signal a PID enumerated from the box's own PID namespace.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGINT); }
    }
}

/// A directory only its owner enters.
fn private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// Run the box asked for and return its exit code: the root's shell, or the command.
pub fn run(a: &Asked) -> io::Result<i32> {
    let muk = muk()?;
    let terminal = a.input == Input::Inherit && a.cmd.is_empty() && at_terminal();
    let shell;
    let argv: &[String] = if a.cmd.is_empty() { shell = prompt_shell::argv(Shell { bash: a.root.join("bin/bash").exists(), other: a.other, edits: terminal }); &shell } else { a.cmd };
    let _ = std::fs::remove_dir_all(a.dir);
    private_dir(a.dir)?;
    let gone = Gone(a.dir.to_path_buf());
    // With the network, the host's own (lent by the name that is each process's own: muk is in it as this process
    // is, and so is the box it makes) and its resolver's file, where the root looks for it.
    let mut resolver = None;
    if a.network {
        if let (Ok(text), Some(inside)) = (std::fs::read_to_string("/etc/resolv.conf"), resolver_inside(a.root)) {
            let file = a.dir.join("resolv.conf");
            std::fs::write(&file, text)?;
            resolver = Some((file.to_string_lossy().into_owned(), inside));
        }
    }
    let lent = Lent {
        root: a.root.to_string_lossy().into_owned(),
        written: a.written,
        binds: a.binds.to_vec(),
        uid: rustix::process::getuid().as_raw(),
        gid: rustix::process::getgid().as_raw(),
        network: a.network.then(|| "/proc/self/ns/net".to_string()),
        resolver,
        console: None,
    };
    let term = std::env::var("TERM").ok().filter(|t| t != "dumb" && at_terminal()).unwrap_or_default();
    let env = bundle::environment(argv, &Told { term, zone: zone(), more: a.more.to_vec() });
    let screen = terminal.then(|| rustix::termios::tcgetwinsize(std::io::stdin()).map_or((80, 24), |w| (w.ws_col.max(1), w.ws_row.max(1))));
    let made = bundle::bundle(&Run { argv, env: &env, cwd: a.cwd, hostname: a.hostname, screen }, &lent);
    std::fs::write(a.dir.join("config.json"), made.config.as_bytes())?;
    let at = a.dir.to_string_lossy().into_owned();

    // From here a signal to this process is the box's to hear of: kept until the box has ended.
    let signals = Signals::new()?;
    let ended = (|| -> io::Result<i32> {
        if !terminal {
            let mut command = Command::new(&muk);
            command.args(made.words(&at, None, a.id)).stdin(match a.input {
                Input::Inherit => Stdio::inherit(),
                Input::Eof => Stdio::null(),
            });
            let mut child = signals.spawn(&mut command, libc::SIGKILL).map_err(said(muk.display()))?;
            return signals.wait(&mut child, None, a.cmd.is_empty(), interrupt_guest);
        }
        // A terminal of the box's own: muk makes it and sends its other end here, and `prompt attach` holds it.
        let socket = a.dir.join("console");
        let socket = if socket.as_os_str().len() < 100 { socket } else { std::env::temp_dir().join(format!("ricebox-{}.console", std::process::id())) };
        let _ = std::fs::remove_file(&socket);
        let listener = std::os::unix::net::UnixListener::bind(&socket)?;
        let _unnamed = Gone(socket.clone());
        let mut child = signals.spawn(Command::new(&muk).args(made.words(&at, Some(&socket.to_string_lossy()), a.id)), libc::SIGKILL).map_err(said(muk.display()))?;
        let terminal = match terminal_from(&listener, &mut child, &signals)? {
            Console::Terminal(fd) => fd, Console::Ended(code) => return Ok(code),
        };
        let fd = terminal.as_raw_fd();
        let holder = attach()?;
        let mut held = Command::new(&holder);
        held.args(["attach", "3"]);
        // SAFETY: between fork and exec, calls that allocate nothing: the terminal's descriptor as the 3 it is told.
        unsafe { held.pre_exec(move || {
            if fd == 3 { if libc::fcntl(3, libc::F_SETFD, 0) < 0 { return Err(io::Error::last_os_error()); } }
            else if libc::dup2(fd, 3) < 0 { return Err(io::Error::last_os_error()); }
            Ok(())
        }) };
        let mut holding = signals.spawn(&mut held, libc::SIGTERM).map_err(said(holder.display()))?;
        drop(terminal);
        signals.wait(&mut child, Some(&mut holding), true, interrupt_guest)
    })();
    drop(gone);
    ended
}

/// Why this machine makes no box, where it makes none.
#[derive(Debug)]
pub enum NoBox {
    /// muk makes a box on x86-64 only.
    NotThisMachine,
    /// muk is not there to be run: what looking for it said.
    NoMuk(String),
    /// muk was refused: what it said. A kernel may have user namespaces off for everyone
    /// (user.max_user_namespaces=0, or kernel.unprivileged_userns_clone=0); Ubuntu 23.10 and later keep them, through
    /// AppArmor, from a program no profile lets make them.
    Refused(String),
}

/// Whether this machine lets a box be made, asked of muk itself: a box whose root holds muk alone, which says how
/// it is used and ends. Where none can be made, a root runs translated, as in a browser.
pub fn no_box() -> Option<NoBox> {
    if !cfg!(target_arch = "x86_64") { return Some(NoBox::NotThisMachine); }
    let muk = match muk() { Ok(m) => m, Err(e) => return Some(NoBox::NoMuk(e.to_string())) };
    // (a place of each asking's own: two threads of one process may ask at once)
    static ASKED: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("ricebox-box-check-{}-{}", std::process::id(), ASKED.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&dir);
    let _gone = Gone(dir.clone());
    let asked = (|| -> io::Result<std::process::Output> {
        std::fs::create_dir_all(dir.join("root/root"))?;
        std::fs::copy(&muk, dir.join("root/muk"))?;
        let argv = ["/muk".to_string()];
        let lent = Lent { root: dir.join("root").to_string_lossy().into_owned(), written: true, uid: rustix::process::getuid().as_raw(), gid: rustix::process::getgid().as_raw(), ..Lent::default() };
        let made = bundle::bundle(&Run { argv: &argv, env: &[], cwd: "/root", hostname: "ricebox", screen: None }, &lent);
        std::fs::write(dir.join("config.json"), &made.config)?;
        Command::new(&muk).args(made.words(&dir.to_string_lossy(), None, "check")).stdin(std::process::Stdio::null()).output()
    })();
    let said = match asked { Ok(o) => String::from_utf8_lossy(&o.stderr).into_owned(), Err(e) => return Some(NoBox::Refused(e.to_string())) };
    // In its box, muk run with no words says how it is used: the box was made.
    if said.contains("usage: muk run") { return None; }
    Some(NoBox::Refused(said.lines().next().unwrap_or("").trim().to_string()))
}

/// A root copied to be one of its own for whoever writes it. The destination
/// is unpublished: finish its files, hard links and directory modes before
/// the caller renames it. The original root is only read.
pub fn copy_root(from: &Path, to: &Path) -> io::Result<()> {
    use std::collections::HashMap;
    use std::fs::{File, OpenOptions};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Mutex};

    #[derive(Default)]
    struct Plan {
        files: Vec<(PathBuf, PathBuf)>,
        modes: Vec<(PathBuf, std::fs::Permissions)>,
    }
    fn walk(from: &Path, to: &Path, plan: &mut Plan) -> io::Result<()> {
        std::fs::create_dir(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let (src, dst) = (entry.path(), to.join(entry.file_name()));
            if kind.is_dir() { walk(&src, &dst, plan)?; }
            else if kind.is_symlink() { std::os::unix::fs::symlink(std::fs::read_link(&src)?, dst)?; }
            else if kind.is_file() { plan.files.push((src, dst)); }
        }
        plan.modes.push((to.to_owned(), std::fs::metadata(from)?.permissions()));
        Ok(())
    }

    #[derive(Default)]
    struct HardLinks {
        first: HashMap<(u64, u64), PathBuf>,
        pending: Vec<(PathBuf, PathBuf)>,
    }
    let mut plan = Plan::default();
    walk(from, to, &mut plan)?;
    let links = Mutex::new(HardLinks::default());
    let can_clone = AtomicBool::new(true);
    let copy_one = |from: &Path, to: &Path| -> io::Result<()> {
        let mut src = File::open(from)?;
        let meta = src.metadata()?;
        if !meta.is_file() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "root file changed kind")); }
        if meta.nlink() > 1 {
            let mut links = links.lock().map_err(|_| io::Error::other("root hard-link map poisoned"))?;
            let inode = (meta.dev(), meta.ino());
            if let Some(first) = links.first.get(&inode).cloned() {
                links.pending.push((first, to.to_owned()));
                return Ok(());
            }
            links.first.insert(inode, to.to_owned());
        }
        // The destination is new and private until all workers succeed. Reuse the
        // opened source for its identity, mode, and data instead of resolving it again.
        let mut dst = OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?;
        // Cloning the whole file avoids probing for EOF on COW filesystems. A
        // declined clone is never assumed to be a copy: use the same descriptors
        // for the ordinary kernel-assisted path, even under a restrictive umask.
        if can_clone.load(Ordering::Relaxed) {
            match rustix::fs::ioctl_ficlone(&dst, &src) {
                Ok(()) => return dst.set_permissions(meta.permissions()),
                Err(_) => { can_clone.store(false, Ordering::Relaxed); dst.set_len(0)?; }
            }
        }
        io::copy(&mut src, &mut dst)?;
        dst.set_permissions(meta.permissions())
    };
    const BATCH: usize = 16;
    let workers = std::thread::available_parallelism().map_or(1, usize::from)
        .min(4).min(plan.files.len().div_ceil(BATCH));
    let next = AtomicUsize::new(0);
    let copy = || -> io::Result<()> {
        loop {
            let at = next.fetch_add(BATCH, Ordering::Relaxed);
            if at >= plan.files.len() { return Ok(()); }
            for (src, dst) in &plan.files[at..plan.files.len().min(at + BATCH)] { copy_one(src, dst)?; }
        }
    };
    std::thread::scope(|scope| {
        let mut active = Vec::new();
        for _ in 1..workers { active.push(std::thread::Builder::new().spawn_scoped(scope, copy)?); }
        copy()?;
        for worker in active { worker.join().map_err(|_| io::Error::other("root copy worker panicked"))??; }
        Ok::<_, io::Error>(())
    })?;
    for (source, link) in links.into_inner().map_err(|_| io::Error::other("root hard-link map poisoned"))?.pending {
        std::fs::hard_link(source, link)?;
    }
    for (dir, mode) in plan.modes { std::fs::set_permissions(dir, mode)?; }
    Ok(())
}

#[cfg(test)]
#[path = "run.test.rs"]
mod tests;
