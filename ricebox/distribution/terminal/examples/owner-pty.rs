//! Test-only driver: exercise the production owner and real attach helper after allocation of the
//! two PTYs. No muk, console socket, package installation or special production mode is involved.
#[path = "../../src/run/children.rs"]
mod children;
use children::Signals;
use std::{env, fs, io, thread};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

fn gate(name: &str) -> io::Result<()> {
    let end = Instant::now() + Duration::from_secs(12);
    while !std::path::Path::new(name).is_file() {
        if Instant::now() >= end { return Err(io::Error::new(io::ErrorKind::TimedOut, name.to_owned())); }
        thread::sleep(Duration::from_millis(4));
    }
    Ok(())
}

fn mask() -> [i32; 4] {
    // SAFETY: only read the current mask into a valid local signal set.
    unsafe {
        let mut set = std::mem::zeroed();
        assert_eq!(libc::sigprocmask(libc::SIG_BLOCK, std::ptr::null(), &mut set), 0);
        [libc::SIGHUP, libc::SIGTERM, libc::SIGINT, libc::SIGCHLD].map(|s| libc::sigismember(&set,s))
    }
}

fn run(args: &[String]) -> io::Result<u8> {
    if args[1] == "guest" {
        let mut terminal = fs::OpenOptions::new().write(true).open(&args[2])?;
        fs::write("guest", std::process::id().to_string())?;
        gate("write")?;
        let chunk = [b'Q'; 4096];
        for _ in 0..if matches!(args[3].as_str(), "drain" | "stalled-term") {128} else {1} { terminal.write_all(&chunk)?; }
        return Ok(37);
    }
    let [_, mode, prompt, master, slave] = args else { return Err(io::Error::other("bad fixture arguments")); };
    let fd: i32 = master.parse().map_err(io::Error::other)?;
    // The broker passed the master to this driver. Pass it on only to the real holder.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 { return Err(io::Error::last_os_error()); }
    let before = mask();
    let code = {
        let events = Signals::new()?;
        let mut guest = events.spawn(Command::new(env::current_exe()?).args(["guest", slave, mode]), libc::SIGKILL)?;
        if mode.starts_with("startup-") {
            // Exercise the owner's readiness primitive on a private idle pipe, not a console socket.
            let (read, _keep_open) = io::pipe()?;
            fs::write("owner", guest.id().to_string())?;
            gate("wait")?;
            events.readable(read.as_raw_fd(), &mut guest)?.ok_or_else(|| io::Error::other("idle pipe readable"))?
        } else {
            let mut cmd = Command::new(prompt);
            cmd.args(["attach", "3"]);
            // SAFETY: one valid inherited fd is made available as 3 across exec.
            unsafe { cmd.pre_exec(move || {
                if (if fd == 3 { libc::fcntl(fd, libc::F_SETFD, 0) } else { libc::dup2(fd, 3) }) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            }); }
            let mut holder = events.spawn(&mut cmd, libc::SIGTERM)?;
            unsafe { libc::close(fd); }
            fs::write("owner", format!("{} {}", guest.id(), holder.id()))?;
            gate("wait")?;
            if mode == "pending" {
                let mut set = unsafe { std::mem::zeroed() };
                // SAFETY: the test only observes whether its own TERM is still pending.
                unsafe { libc::sigpending(&mut set); }
                fs::write("pending", if unsafe { libc::sigismember(&set, libc::SIGTERM) }==1 { "yes" } else { "no" })?;
            }
            events.wait(&mut guest, Some(&mut holder), true, |_| {})?
        }
    };
    fs::write("mask", if mask()==before {"restored"} else {"changed"})?;
    Ok(code as u8)
}
fn main() -> ExitCode {
    match run(&env::args().collect::<Vec<_>>()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => { eprintln!("{e}"); ExitCode::FAILURE }
    }
}
