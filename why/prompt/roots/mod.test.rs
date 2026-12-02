//! The tests of why's part of a root: which it takes, from where, made ready for a Prompt, said in its words. What
//! a root is on a device is ricebox's, and tested there (ricebox/distribution/src).
use super::*;
use std::fs;
use std::io::Write;

fn fresh(tag: &str) -> PathBuf {
    let d = crate::fs::testing::dir(&format!("why-root-{tag}"));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn header(name: &str, kind: u8, size: usize, link: &str) -> Vec<u8> {
    let mut h = vec![0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..108].copy_from_slice(b"0000755\0");
    h[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    h[156] = kind;
    h[157..157 + link.len()].copy_from_slice(link.as_bytes());
    h[148..156].copy_from_slice(b"        ");
    let sum: u64 = h.iter().map(|&b| b as u64).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    h
}

fn tar(members: &[(&str, u8, &[u8], &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, kind, body, link) in members {
        out.extend(header(name, *kind, body.len(), link));
        out.extend_from_slice(body);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.extend(vec![0u8; 1024]);
    out
}

#[test]
#[cfg(target_os = "linux")]
fn a_distribution_root_is_taken_only_at_its_pin_made_ready_for_a_prompt_and_held() {
    let d = fresh("distro");
    let t = tar(&[("etc/", b'5', b"", ""), ("etc/apt/", b'5', b"", ""), ("etc/apt/apt.conf.d/", b'5', b"", ""),
        ("./", b'5', b"", ""), ("usr/", b'5', b"", ""), ("usr/bin/", b'5', b"", ""), ("usr/bin/dash", b'0', b"#!elf", ""), ("bin", b'2', b"", "usr/bin"), ("usr/bin/sh", b'2', b"", "dash")]);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&t).unwrap();
    let archive = gz.finish().unwrap();
    fs::write(d.join("a.tar.gz"), &archive).unwrap();
    let data = d.join("data");
    // Not Ubuntu's own archive: taken by Ubuntu's pin, it is refused, and nothing of it is left.
    let e = install_distro(&data, distro("ubuntu").unwrap(), &d.join("a.tar.gz")).unwrap_err();
    assert!(e.contains("Not a known release") || e.contains("知らないリリース"), "{e}");
    assert!(held(&data).is_empty() && current(&data).is_none());
    // Pinned as what it is, it goes in, is made current, and is ready for a Prompt's one user.
    let (sha, n) = ricebox::digest_of(&archive[..]).unwrap();
    let pinned = Distro { id: "ubuntu", name: "Ubuntu", version: "0", url: "", sha256: Box::leak(sha.clone().into_boxed_str()), bytes: n };
    let r = install_distro(&data, &pinned, &d.join("a.tar.gz")).unwrap();
    assert_eq!((r.distro.as_deref(), r.files), (Some("ubuntu"), 1));
    let (tree, about) = current(&data).unwrap();
    assert_eq!(about.sha256, sha);
    assert!(fs::read_to_string(tree.join("etc/apt/apt.conf.d/00why")).unwrap().contains("APT::Sandbox::User \"root\""));
    assert!(tree.join("bin/sh").exists());
    assert_eq!(list(&data, "/usr/bin").unwrap().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["dash", "sh"]);
    for no in ["usr", "/usr/../.."] { let e = list(&data, no).unwrap_err(); assert!(e.contains("Not a path from /") || e.contains("/ からのパス"), "{no}: {e}"); }
    let e = list(&data, "/bin").unwrap_err();
    assert!(e.contains("Not a directory of the root") || e.contains("root のディレクトリ"), "{e}");
    // Another made current, then this one again without fetching: it is held.
    fs::remove_file(system_dir(&data).join("current")).unwrap();
    assert!(current(&data).is_none());
    assert_eq!(use_held(&data, &sha).unwrap().version, "0");
    assert!(use_held(&data, &"0".repeat(64)).is_none());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn only_a_pinned_release_is_taken() {
    let d = fresh("pin");
    fs::write(d.join("b.tar.zst"), b"not the release").unwrap();
    for e in [identify(&d.join("b.tar.zst")).unwrap_err(), install(&d.join("data"), &d.join("b.tar.zst")).unwrap_err()] {
        assert!(e.contains("Not a known release") || e.contains("知らないリリース"), "{e}");
    }
    assert!(!system_dir(&d.join("data")).exists());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_root_comes_from_the_remote_then_the_publishers_then_the_release_channel() {
    let r = &RELEASES[0];
    let ours = format!("{}/v1/os/{}", crate::shipto::DEFAULT_URL, r.sha256);
    assert_eq!(sources("http://127.0.0.1:8787/", r), [format!("http://127.0.0.1:8787/v1/os/{}", r.sha256), ours.clone(), github_url(r)]);
    // A device on the publisher's Remote asks it once.
    assert_eq!(sources(crate::shipto::DEFAULT_URL, r), [ours, github_url(r)]);
}

#[cfg(target_os = "linux")]
#[test]
fn late_install_with_a_registered_prompt_keeps_the_same_inode_through_switch_and_free() {
    use std::os::unix::fs::MetadataExt;
    use std::{process::{Command, Stdio}, thread, time::{Duration, Instant}};
    const CHILD_DATA: &str = "WHY_TEST_LATE_ROOT_INSTALL";
    fn wait(path: &Path) {
        let until = Instant::now() + Duration::from_secs(12);
        while !path.is_file() {
            assert!(Instant::now() < until, "timed out: {}", path.display());
            thread::sleep(Duration::from_millis(3));
        }
    }
    let child = std::env::var_os(CHILD_DATA);
    let data = child.as_ref().map(PathBuf::from).unwrap_or_else(|| fresh("put-with-live-prompt"));
    let system = system_dir(&data);
    let repos = data.join("repos");
    let staged = |content: &[u8], version: &str| {
        let t = tar(&[("bin", b'5', b"", ""), ("bin/sh", b'0', content, "")]);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&t).unwrap();
        let bytes = gz.finish().unwrap();
        let (sha, n) = ricebox::digest_of(&bytes[..]).unwrap();
        let root = ricebox::prepare(&system, &bytes[..], Pin { sha256: &sha, bytes: n }, Form::TarGz,
            About { name: "fixture", version, distro: None }, |_| Ok(())).unwrap();
        (root, sha)
    };
    if child.is_some() {
        let (b, sha) = staged(b"first pinned shell", "loser");
        fs::write(data.join("second.ready"), b"").unwrap();
        wait(&data.join("second.go"));
        assert_eq!(finish_install(&data, &sha, b).unwrap().version, "winner");
        return;
    }
    // A and B are actual OS processes. Both passed the absence check before either may publish.
    let (a, sha) = staged(b"first pinned shell", "winner");
    let mut b = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "roots::tests::late_install_with_a_registered_prompt_keeps_the_same_inode_through_switch_and_free"])
        .env(CHILD_DATA, &data).stdin(Stdio::null()).spawn().unwrap();
    wait(&data.join("second.ready"));
    assert_eq!(finish_install(&data, &sha, a).unwrap().version, "winner");
    let root = current(&data).unwrap().0;
    let handle = fs::File::open(root.join("bin/sh")).unwrap();
    let ino = handle.metadata().unwrap().ino();
    // Actual native Prompt registration and Free, including the preparing and running record states.
    let mut prompt = crate::prompt::running::record(&data, "fixture", false, &root).unwrap();
    let (other, other_sha) = staged(b"a different pinned shell", "other");
    let id = format!("root:{sha}");
    finish_install(&data, &other_sha, other).unwrap();
    for state in ["preparing", "running"] {
        if state == "running" { prompt.ready().unwrap(); }
        let freed = crate::storage::free(&data, &repos, std::slice::from_ref(&id), &[]);
        assert!(freed.removed.is_empty() && freed.kept.iter().any(|(k, _)| k == &id), "{state}: {freed:?}");
    }
    fs::write(data.join("second.go"), b"").unwrap();
    assert!(b.wait().unwrap().success());
    assert_eq!(current(&data).unwrap().1.sha256, sha);
    assert_eq!(fs::metadata(root.join("bin/sh")).unwrap().ino(), ino);
    assert!(handle.metadata().unwrap().nlink() > 0);
    drop(prompt);
    // A cheap 'already installed' result must be rechecked at commit if a different root won and Free ran.
    let (before_free, _) = staged(b"first pinned shell", "ignored");
    use_held(&data, &other_sha).unwrap();
    let freed = crate::storage::free(&data, &repos, std::slice::from_ref(&id), &[]);
    assert_eq!(freed.removed, [id]);
    assert!(finish_install(&data, &sha, before_free).is_err());
    assert_eq!(current(&data).unwrap().1.sha256, other_sha);
    fs::remove_dir_all(data).unwrap();
}
