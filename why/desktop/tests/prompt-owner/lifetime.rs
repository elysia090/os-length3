// The native output actor itself, on real merged pipes and owned Linux children. Only the
// event sink substitutes for Tauri; the read-error case injects a failure at the Read boundary.
use super::{owner::{Owner, Reaper, poll}, output::{self, Event}, WAIT};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Instant;

fn child(code: &str, retain: bool) -> (Arc<Owner>, Reaper, io::PipeReader, Option<io::PipeWriter>) {
    let (reader, writer) = io::pipe().unwrap();
    let other = retain.then(|| writer.try_clone().unwrap());
    let child = Command::new("python3").args(["-B", "-c", code])
        .stdin(Stdio::piped()).stdout(writer.try_clone().unwrap()).stderr(writer).spawn().unwrap();
    let (owner, reaper) = Owner::start(child).unwrap();
    (owner, reaper, reader, other)
}

fn await_end(owner: &Owner) {
    let end = Instant::now() + WAIT;
    while owner.observe(|pid| pid).is_some() {
        assert!(Instant::now() < end);
        thread::yield_now();
    }
}

/// Until nothing can read what `pipe` writes. The actor has closed its end, but the child another test is starting
/// holds a copy of every descriptor here from its fork to its exec.
fn await_no_reader(pipe: &io::PipeWriter) {
    let mut fd = [libc::pollfd { fd: pipe.as_raw_fd(), events: 0, revents: 0 }];
    poll(&mut fd, WAIT.as_millis() as i32).unwrap();
    assert_ne!(fd[0].revents & libc::POLLERR, 0, "the output's reader was kept");
}

fn spawn_output(pipe: impl Read + AsRawFd + Send + 'static, reaper: Reaper) -> (mpsc::Receiver<Event>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let watcher = thread::spawn(move || output::watch(pipe, reaper, |e| { let _ = tx.send(e); }));
    (rx, watcher)
}

fn transcript(rx: mpsc::Receiver<Event>, watcher: thread::JoinHandle<()>, want_exit: Event) -> String {
    let mut text = String::new();
    loop {
        match rx.recv_timeout(WAIT).expect("the actual terminal event did not arrive") {
            Event::Text(t) => text.push_str(&t),
            exit => { assert_eq!(exit, want_exit); break; }
        }
    }
    watcher.join().unwrap();
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected), "one final event, nothing after it");
    text
}

struct Snapshot {
    read: io::PipeReader,
    first: bool,
    wait: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
}
impl AsRawFd for Snapshot { fn as_raw_fd(&self) -> RawFd { self.read.as_raw_fd() } }
impl Read for Snapshot {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.first {
            self.first = false;
            return Err(io::ErrorKind::Interrupted.into());
        }
        if let Some((at, resume)) = self.wait.take() {
            at.send(()).unwrap();
            resume.recv_timeout(WAIT).unwrap();
        }
        let most = out.len().min(2);
        self.read.read(&mut out[..most])
    }
}

#[test]
fn one_exit_and_the_exact_kernel_prefix_when_fifo_and_pidfd_are_ready_together() {
    for retained in [false, true] {
        let (owner, reaper, reader, mut other) = child(r#"
import os
os.write(1,b'\xff\xe3\x81\x82Q\xe2\x82')
os._exit(37)
"#, retained);
        await_end(&owner);
        let mut fd = [
            libc::pollfd { fd: reader.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: reaper.identity().as_raw_fd(), events: libc::POLLIN, revents: 0 },
        ];
        poll(&mut fd, 0).unwrap();
        assert_ne!(fd[1].revents & libc::POLLIN, 0);
        assert_ne!(fd[0].revents & libc::POLLIN, 0);
        assert_eq!(fd[0].revents & libc::POLLHUP != 0, !retained);

        let (before, reached) = mpsc::channel();
        let (proceed, wait) = mpsc::channel();
        let (rx, watch) = spawn_output(Snapshot {read: reader, first: true, wait: Some((before, wait))}, reaper);
        reached.recv_timeout(WAIT).unwrap();
        // At this point production captured FIONREAD and has not read its first byte.
        if let Some(keeper) = &mut other { keeper.write_all(b"late bytes").unwrap(); }
        proceed.send(()).unwrap();
        assert_eq!(transcript(rx, watch, Event::Exit { code: 37, read_error: None }), "�あQ�");
        if let Some(keeper) = &mut other {
            await_no_reader(keeper);
            assert_eq!(keeper.write(b"!").unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        }
    }
}

struct ReadEnd {
    read: io::PipeReader,
    lose_after: Option<usize>,
    gone: mpsc::Sender<()>,
}
impl AsRawFd for ReadEnd { fn as_raw_fd(&self) -> RawFd { self.read.as_raw_fd() } }
impl Read for ReadEnd {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let Some(left) = self.lose_after else { return self.read.read(out) };
        if left == 0 { return Err(io::Error::other("injected read failure")); }
        let most = out.len().min(left);
        let got = self.read.read(&mut out[..most])?;
        self.lose_after = Some(left - got);
        Ok(got)
    }
}
impl Drop for ReadEnd { fn drop(&mut self) { let _ = self.gone.send(()); } }

#[test]
fn eof_or_read_error_retire_only_output_keep_controls_and_flush_decoder() {
    for error in [false, true] {
        let program = format!(r#"
import os, signal
signal.alarm(24)
os.write(1,b'A\xe3\x81')
{}
while True:
    signal.pause()
"#, if error { "os.write(1,b'unread')" } else { "os.close(1)\nos.close(2)" });
        let (owner, reaper, reader, _) = child(&program, false);
        let (gone, dropped) = mpsc::channel();
        let (rx, watch) = spawn_output(ReadEnd {read: reader, lose_after: error.then_some(3), gone}, reaper);
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Event::Text("A".into()));
        dropped.recv_timeout(WAIT).expect("output fd was retained while the process stayed alive");
        assert!(owner.observe(|p| p).is_some(), "pipe closure does not close the owner");
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Event::Text("�".into()));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
        owner.stop(|| ()).unwrap();
        let error = error.then(|| "injected read failure".to_owned());
        assert_eq!(transcript(rx, watch, Event::Exit {code: -1, read_error: error}), "");
        assert!(owner.observe(|p| p).is_none());
    }
}

#[test]
fn stop_before_the_reader_wakes_still_leaves_the_buffered_tail() {
    let (owner, reaper, reader, _) = child(r#"
import os, signal
signal.alarm(24)
os.write(1,b'before stop')
while True:
    signal.pause()
"#, false);
    let mut fd=[libc::pollfd {fd:reader.as_raw_fd(),events:libc::POLLIN,revents:0}];
    poll(&mut fd, WAIT.as_millis() as i32).unwrap();
    assert_ne!(fd[0].revents & libc::POLLIN, 0);
    owner.stop(|| ()).unwrap();
    await_end(&owner);
    let (rx, watch) = spawn_output(reader, reaper);
    assert_eq!(transcript(rx, watch, Event::Exit {code: -1, read_error: None}), "before stop");
}
