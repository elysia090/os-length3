//! Only this output actor publishes a final event. The merged pipe reports bytes; the
//! supervisor's pidfd reports lifetime. One ending is not evidence that the other ended.
use super::owner::{nonblocking, poll, Reaper};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, BorrowedFd, RawFd};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Event {
    Text(String),
    Exit { code: i32, read_error: Option<String> },
}

pub(super) fn watch(reader: impl Read + AsRawFd, reaper: Reaper, mut emit: impl FnMut(Event)) {
    let mut pending = Vec::new();
    let read_error = output(reader, reaper.identity(), |bytes| {
        pending.extend_from_slice(bytes);
        let complete = complete_prefix(&pending);
        if complete != 0 {
            emit(Event::Text(String::from_utf8_lossy(&pending[..complete]).into_owned()));
            pending.drain(..complete);
        }
    }).err().map(|e| e.to_string());
    // EOF, error and the final snapshot can all leave a partial character. Only the
    // unresolved suffix is replaced; valid characters split across reads stay whole.
    if !pending.is_empty() {
        emit(Event::Text(String::from_utf8_lossy(&pending).into_owned()));
    }
    // The reader has been dropped, including on a hard read error. Even if the child has
    // closed stdout and still runs, no control lock is held while its real status is waited for.
    let code = reaper.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
    emit(Event::Exit { code, read_error });
}

fn complete_prefix(bytes: &[u8]) -> usize {
    let mut at = 0;
    loop {
        match std::str::from_utf8(&bytes[at..]) {
            Ok(_) => return bytes.len(),
            Err(e) => {
                at += e.valid_up_to();
                match e.error_len() {
                    Some(n) => at += n, // An invalid sequence does not spoil a later partial character.
                    None => return at,
                }
            }
        }
    }
}

fn read_chunk(reader: &mut impl Read, bytes: &mut [u8]) -> io::Result<usize> {
    loop {
        match reader.read(bytes) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => return other,
        }
    }
}

fn output(mut reader: impl Read + AsRawFd, supervisor: BorrowedFd<'_>, mut chunk: impl FnMut(&[u8])) -> io::Result<()> {
    let fd = reader.as_raw_fd();
    nonblocking(fd)?;
    let mut buf = [0u8; 16 * 1024];
    let mut events = [
        libc::pollfd { fd: supervisor.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
    ];
    loop {
        poll(&mut events, -1)?;
        if events[0].revents & (libc::POLLIN | libc::POLLHUP) != 0 {
            // why owns Muk and the guest namespace, not arbitrary holders of an inherited
            // pipe. On observed supervisor exit take one finite FIFO cut, even if POLLIN/HUP
            // is set too. The sole reader cannot lose, reorder or extend the snapshotted prefix
            // by waiting for later descendant writes.
            let mut left = queued(fd)?;
            while left != 0 {
                let most = left.min(buf.len());
                let got = read_chunk(&mut reader, &mut buf[..most])?;
                if got == 0 { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "Prompt output snapshot ended early")); }
                chunk(&buf[..got]);
                left -= got;
            }
            return Ok(());
        }
        if events[0].revents != 0 || events[1].revents & libc::POLLNVAL != 0 {
            return Err(io::Error::other("Prompt output poll failed"));
        }
        // HUP does not discard bytes already queued. Read them before retiring this fd.
        if events[1].revents != 0 {
            match read_chunk(&mut reader, &mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => chunk(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e),
            }
        }
    }
}

fn queued(fd: RawFd) -> io::Result<usize> {
    let mut count = 0i32;
    // SAFETY: one live pipe descriptor and a writable Linux int for the queued byte count.
    if unsafe { libc::ioctl(fd, libc::FIONREAD, &mut count) } < 0 {
        return Err(io::Error::last_os_error());
    }
    usize::try_from(count).map_err(|_| io::Error::other("Invalid Prompt output snapshot"))
}
