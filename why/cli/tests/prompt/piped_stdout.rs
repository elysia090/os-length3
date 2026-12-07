//! At the public CLI, piped stdout means no attach helper, even when stdin is a real terminal.
//! Exercise that selection separately from the real attach helper's broken-output test.
use super::{Home, Started};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::pty::{grantpt, ioctl_tiocgptpeer, openpt, unlockpt, OpenptFlags};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::process::{ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

fn settings(tty: &File) -> Vec<u8> {
    let out = Command::new("stty").arg("-g").stdin(tty.try_clone().unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

fn until<T>(mut ready: impl FnMut() -> Option<T>, what: &str) -> T {
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(value) = ready() { return value; }
        assert!(Instant::now() < limit, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

// Never hang the test if a regressed owner redirects output to the tty, or leaves a writer alive.
fn output(reader: &mut ChildStdout, buf: &mut [u8]) -> usize {
    let by = Timespec { tv_sec: 5, tv_nsec: 0 };
    assert_eq!(poll(&mut [PollFd::new(&*reader, PollFlags::IN)], Some(&by)).unwrap(), 1,
        "reader must receive bytes or EOF");
    reader.read(buf).unwrap()
}

fn expect_bytes(reader: &mut ChildStdout, expected: &[u8]) {
    let mut seen = vec![0; expected.len()];
    let mut at = 0;
    while at < seen.len() {
        let n = output(reader, &mut seen[at..]);
        assert!(n != 0, "premature end of Prompt output");
        at += n;
    }
    assert_eq!(seen, expected);
}

#[test]
fn a_prompt_with_a_terminal_input_and_a_pipe_reader_preserves_the_terminal() {
    let home = Home::new("prompt-piped-stdout");
    let check = home.run("en", &["root", "check", "--json"]);
    let reported = serde_json::from_str::<serde_json::Value>(&check.stdout).unwrap();
    if !reported["native"].as_bool().expect("root check reports native availability") {
        eprintln!("skipped: native boxes unavailable: {}", check.stdout);
        return;
    }
    let digest = "5".repeat(64);
    assert!(home.root_of(&digest, "terminal-test", &[]), "a Linux test root needs /bin/sh and ldd");
    home.use_root(&digest);
    home.dotfiles(&[(".setup", ":")]);

    for reader_leaves in [false, true] {
        let repo = if reader_leaves { "reader-left" } else { "reader-stayed" };
        // The guest deliberately handles EPIPE. Its distinctive exit status proves the owner
        // didn't die of SIGPIPE or invent a successful completion on the guest's behalf.
        home.repo(repo, &[("check.sh", "trap '' PIPE
printf 'ready\n' || exit 81
: > ready
IFS= read -r reply || exit 82
[ \"$reply\" = go ] || exit 83
if printf 'tail\n'; then printf delivered > outcome; exit 37; fi
printf rejected > outcome
exit 73\n")]);

        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let master = openpt(flags).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let tty = File::from(ioctl_tiocgptpeer(&master, flags).unwrap());
        let mut keys = File::from(master);
        let before = settings(&tty);
        let error = home.path(&format!("{repo}.stderr"));
        let mut why = Started(home.command("en", &["prompt", repo])
            .stdin(tty.try_clone().unwrap()).stdout(Stdio::piped()).stderr(File::create(&error).unwrap())
            .spawn().unwrap());
        let mut reader = why.0.stdout.take().unwrap();
        keys.write_all(b". ./check.sh\n").unwrap();
        let ready = home.path(&format!("repos/{repo}/ready"));
        until(|| {
            assert!(why.0.try_wait().unwrap().is_none(), "Prompt exited before ready: {}", fs::read_to_string(&error).unwrap());
            ready.exists().then_some(())
        }, "guest readiness");
        expect_bytes(&mut reader, b"ready\n");
        let listed = home.run("en", &["prompt", "ls", "--json"]);
        let rows = serde_json::from_str::<serde_json::Value>(&listed.stdout).unwrap();
        assert_eq!(listed.code, 0, "{listed:?}");
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["repo"], repo);
        assert_eq!(rows[0]["preparing"], false);
        assert_eq!(settings(&tty), before, "piped stdout must not take the input tty raw");

        let kept = if reader_leaves { drop(reader); None } else { Some(reader) };
        keys.write_all(b"go\n").unwrap();
        let status = until(|| why.0.try_wait().unwrap(), "CLI and its guest to exit");
        assert_eq!(status.code(), Some(if reader_leaves { 73 } else { 37 }), "{}", fs::read_to_string(&error).unwrap());
        assert_eq!(fs::read_to_string(home.path(&format!("repos/{repo}/outcome"))).unwrap(),
            if reader_leaves { "rejected" } else { "delivered" });
        if let Some(mut reader) = kept {
            expect_bytes(&mut reader, b"tail\n");
            assert_eq!(output(&mut reader, &mut [0]), 0, "a writer stayed alive");
        }
        assert_eq!(settings(&tty), before);
        let listed = home.run("en", &["prompt", "ls", "--json"]);
        assert_eq!(listed.code, 0, "{listed:?}");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&listed.stdout).unwrap(), serde_json::json!([]));
    }
}
