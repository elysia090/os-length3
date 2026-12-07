#![cfg(target_os = "linux")]
// The exact production owner used by the native IPC, with disposable local subprocesses.
// No webview, shell commands from a browser, or user repo is involved in this fixture.
#[path = "../src/shells/owner.rs"]
mod owner;
#[path = "../src/shells/output.rs"]
mod output;
#[path = "prompt-owner/lifetime.rs"]
mod lifetime;

use owner::{Answer, Owner, Reaper, Refused, INPUT_BYTES, INPUT_ITEMS};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::{ChildStdout, Command, ExitStatus, Stdio};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(8);
const NO_READ: &str = r#"
import os, signal
signal.alarm(24)
signal.signal(signal.SIGINT, lambda *args: os.write(1, b'I'))
os.write(1, b'R')
while True:
    signal.pause()
"#;
const ECHO: &str = r#"
import os, signal
signal.alarm(24)
os.write(1, b'R')
while data := os.read(0, 65536):
    view = memoryview(data)
    while view:
        view = view[os.write(1, view):]
"#;

struct Prompt {
    owner: Arc<Owner>,
    out: ChildStdout,
    reaper: Option<Reaper>,
}

impl Prompt {
    fn new(code: &str, args: &[String]) -> Self {
        let mut child = Command::new("python3").args(["-B", "-c", code]).args(args)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let out = child.stdout.take().unwrap();
        let (owner, reaper) = Owner::start(child).unwrap();
        let mut instance = Self { owner, out, reaper: Some(reaper) };
        assert_eq!(instance.read(1), b"R");
        instance
    }
    fn read(&mut self, n: usize) -> Vec<u8> { exact(&mut self.out, n) }
    fn pid(&self) -> u32 { self.owner.observe(|pid| pid).unwrap() }
    fn relay(&self, bytes: Vec<u8>) -> Result<mpsc::Receiver<Answer>, Refused> {
        let (tx, rx) = mpsc::channel();
        self.owner.admit(bytes, move |answer| { let _ = tx.send(answer); })?;
        Ok(rx)
    }
    fn reaping(&mut self) -> mpsc::Receiver<io::Result<ExitStatus>> {
        let r = self.reaper.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || { let _ = tx.send(r.wait()); });
        rx
    }
    fn stop(&mut self) {
        let owner = self.owner.clone();
        bound(move || owner.stop(|| ())).unwrap();
        assert_eq!(self.reaping().recv_timeout(WAIT).unwrap().unwrap().signal(), Some(libc::SIGKILL));
        assert!(self.owner.observe(|pid| pid).is_none());
    }
}

fn bound<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || { let _ = tx.send(f()); });
    rx.recv_timeout(WAIT).expect("control waited for input")
}

fn poll_read(fd: i32, timeout: Duration) -> bool {
    let mut p = libc::pollfd {fd, events: libc::POLLIN, revents: 0};
    let n = unsafe { libc::poll(&mut p, 1, timeout.as_millis() as i32) };
    assert!(n >= 0, "poll: {}", io::Error::last_os_error());
    n != 0
}

fn exact(f: &mut (impl Read + AsRawFd), count: usize) -> Vec<u8> {
    let end = Instant::now() + WAIT;
    let mut out = vec![0; count];
    let mut at = 0;
    while at != count {
        let remaining = end.saturating_duration_since(Instant::now());
        assert!(poll_read(f.as_raw_fd(), remaining), "waited for bytes {at}/{count}");
        let n = f.read(&mut out[at..]).unwrap();
        assert!(n > 0, "unexpected EOF at {at}/{count}");
        at += n;
    }
    out
}

fn pipe_floor(f: &File) -> usize {
    // Shrink only this test's empty pipe. Linux rounds up to its page size, which
    // differs across desktop architectures. Use the actual resulting capacity.
    let n = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETPIPE_SZ, 4096) };
    assert!(n > 0);
    assert_eq!(unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETPIPE_SZ) }, n);
    n as usize
}

fn queued(f: &File) -> usize {
    let mut n = 0i32;
    assert_eq!(unsafe { libc::ioctl(f.as_raw_fd(), libc::FIONREAD, &mut n) }, 0);
    n as usize
}

fn left_at(f: &File, wanted: usize) {
    let end = Instant::now() + WAIT;
    while queued(f) != wanted {
        assert!(Instant::now() < end, "the pipe never held {wanted} bytes");
        thread::yield_now();
    }
}

/// A second descriptor of the test child's private read end: cancellation must work even if
/// killing the child cannot make the writer see BrokenPipe on this still-open pipe.
fn tap(pid: u32) -> File { File::open(format!("/proc/{pid}/fd/0")).unwrap() }

#[test]
fn one_blocked_prompt_does_not_own_the_others_and_control_is_out_of_band() {
    let mut a = Prompt::new(NO_READ, &[]);
    let mut b = Prompt::new(ECHO, &[]);
    let mut kept = tap(a.pid());
    let cap = pipe_floor(&kept);
    let attempted = INPUT_BYTES / 2;
    assert!(attempted > cap);
    let first = a.relay(vec![b'A'; attempted]).unwrap();
    left_at(&kept, cap);
    assert!(matches!(first.try_recv(), Err(mpsc::TryRecvError::Empty)));

    assert_eq!(a.relay(vec![0; INPUT_BYTES + 1]).unwrap_err(), Refused::TooLarge);
    assert_eq!(a.relay(vec![0; INPUT_BYTES]).unwrap_err(), Refused::Full);
    let pending: Vec<_> = (1..INPUT_ITEMS).map(|_| a.relay(vec![b'B']).unwrap()).collect();
    assert_eq!(a.relay(vec![b'X']).unwrap_err(), Refused::Full);
    let other = b.relay("unrelated café".as_bytes().to_vec()).unwrap();
    assert_eq!(b.read("unrelated café".len()), "unrelated café".as_bytes());
    assert_eq!(other.recv_timeout(WAIT).unwrap(), Ok(()));

    let owner = a.owner.clone();
    bound(move || owner.interrupt()).unwrap();
    assert_eq!(a.read(1), b"I");
    assert_eq!(first.recv_timeout(WAIT).unwrap(), Err((Refused::Interrupted, cap)));
    for r in pending { assert_eq!(r.recv_timeout(WAIT).unwrap(), Err((Refused::Interrupted, 0))); }
    assert_eq!(exact(&mut kept, cap), vec![b'A'; cap]);
    assert_eq!(queued(&kept), 0);
    let fresh = a.relay(b"next".to_vec()).unwrap();
    assert_eq!(fresh.recv_timeout(WAIT).unwrap(), Ok(()));
    assert_eq!(exact(&mut kept, 4), b"next");

    let last = a.relay(vec![b'C'; attempted]).unwrap();
    left_at(&kept, cap);
    a.stop();
    assert_eq!(last.recv_timeout(WAIT).unwrap(), Err((Refused::Ended, cap)));
    assert_eq!(a.relay(vec![0]).unwrap_err(), Refused::Ended);
    assert_eq!(a.owner.interrupt().unwrap_err().raw_os_error(), Some(libc::ESRCH));
    assert_eq!(exact(&mut kept, cap), vec![b'C'; cap]);
    assert_eq!(kept.read(&mut [0]).unwrap(), 0, "the writer and every producer released their pipe");
    b.stop();
}

#[test]
fn fifo_bytes_and_acknowledgments_survive_short_writes_and_natural_exit() {
    let items = [vec![b'D'; 320 << 10], "日本語🦦".as_bytes().to_vec(), vec![b'Z'; 112 << 10]];
    let want = items.concat();
    let script = r#"
import os, signal, sys
signal.alarm(24)
remaining = int(sys.argv[1])
os.write(1, b'R')
while remaining:
    data = os.read(0, min(2011, remaining))
    assert data
    remaining -= len(data)
    view = memoryview(data)
    while view:
        view = view[os.write(1, view):]
sys.exit(37)
"#;
    let mut p = Prompt::new(script, &[want.len().to_string()]);
    let replies: Vec<_> = items.into_iter().map(|i| p.relay(i).unwrap()).collect();
    assert_eq!(p.read(want.len()), want);
    for reply in replies { assert_eq!(reply.recv_timeout(WAIT).unwrap(), Ok(())); }
    assert_eq!(p.reaping().recv_timeout(WAIT).unwrap().unwrap().code(), Some(37));
    assert_eq!(p.relay(vec![0]).unwrap_err(), Refused::Ended);
}

#[test]
fn broken_pipe_does_not_fake_exit_or_disable_control() {
    const BROKEN: &str = r#"
import os, signal
signal.alarm(24)
os.close(0)
signal.signal(signal.SIGINT, lambda *args: os.write(1, b'I'))
os.write(1, b'R')
while True:
    signal.pause()
"#;
    let mut p = Prompt::new(BROKEN, &[]);
    let reply = p.relay(b"no reader".to_vec()).unwrap().recv_timeout(WAIT).unwrap();
    assert!(matches!(reply, Err((Refused::Write(_), 0))));
    assert!(matches!(p.relay(vec![0]), Err(Refused::Write(_))));
    assert!(p.owner.observe(|pid| pid).is_some());
    let owner = p.owner.clone();
    bound(move || owner.interrupt()).unwrap();
    assert_eq!(p.read(1), b"I");
    p.stop();
}

#[test]
fn output_eof_does_not_take_stop_ownership_away_from_a_live_child() {
    const EARLY_EOF: &str = r#"
import os, signal
signal.alarm(24)
os.write(1, b'R')
os.close(1)
os.close(2)
while True:
    signal.pause()
"#;
    let mut p = Prompt::new(EARLY_EOF, &[]);
    assert!(poll_read(p.out.as_raw_fd(), WAIT));
    assert_eq!(p.out.read(&mut [0]).unwrap(), 0);
    let reaped = p.reaping();
    assert!(p.owner.observe(|pid| pid).is_some());
    let owner = p.owner.clone();
    bound(move || owner.stop(|| ())).unwrap();
    assert_eq!(reaped.recv_timeout(WAIT).unwrap().unwrap().signal(), Some(libc::SIGKILL));
    assert!(p.owner.observe(|pid| pid).is_none());
}
