//! The indexed Ricebox wire format, consumed directly by a native host.
//! The index's external pin admits its namespace. Each pack's name authenticates
//! its digest table; the table authenticates each stored range before decoding.
//! A native projection preserves paths, types, modes, link targets and regular
//! file bytes. It does not reconstruct the tar stream, inode IDs or timestamps.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, Metadata};
use std::io::{self, BufReader, Read};
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;
use std::sync::{Mutex, atomic::{AtomicBool, Ordering}};
use rustix::fs::{self, Mode, OFlags, ResolveFlags};
use serde::Deserialize;
#[cfg(not(feature = "native-indexed-sha"))]
use sha2::{Digest, Sha256};

use crate::{Installed, read::{bad, hex}, unpack::Tree};

mod decode;

const META: u64 = 8 << 20;
const MAX_PACK: u64 = 128 << 20;
const MAX_FILE: u64 = 128 << 20;
const LINE: usize = 32;

// Bound memory and threads. Packs do not depend on one another.
const PACK_WORKERS: usize = 4;
// Very small aliases are cheaper to write than to clone.
const CLONE_MIN: u64 = 1 << 20;
type Ranges<'a> = BTreeMap<usize, Vec<&'a Row>>;

#[derive(Deserialize)]
struct Index {
    name: String,
    version: String,
    sha256: String,
    codec: String,
    dirs: Vec<Dir>,
    files: Vec<Row>,
    links: Vec<Link>,
    packs: Vec<Pack>,
}

#[derive(Deserialize)]
struct Dir { path: String, mode: u32 }
#[derive(Deserialize)]
struct Link { path: String, target: String }
#[derive(Deserialize)]
struct Row {
    path: String, mode: u32, size: u64, pack: usize, at: usize, len: usize,
    #[serde(default)]
    raw: bool,
}
#[derive(Deserialize)]
struct Pack { name: String, bytes: u64 }

/// The trusted input handle stays pinned to the package directory, not a name
/// looked up again while reading assets. A file in it must be a plain file.
pub struct Root {
    package: OwnedFd,
    index: Index,
}

// Identical SHA-256 over identical stored bytes; there is no shortened
// check or interpretation of an unverified range.
#[cfg(feature = "native-indexed-sha")]
fn digest(bytes: &[u8]) -> [u8; 32] {
    let d = ring::digest::digest(&ring::digest::SHA256, bytes);
    let mut out = [0; 32];
    out.copy_from_slice(d.as_ref());
    out
}

#[cfg(not(feature = "native-indexed-sha"))]
fn digest(bytes: &[u8]) -> [u8; 32] { Sha256::digest(bytes).into() }

fn valid_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || b'a' <= b && b <= b'f')
}

fn opened(package: impl AsFd, name: &str, cap: u64, size: Option<u64>) -> io::Result<(File, Metadata)> {
    let f = File::from(fs::openat2(package, name, OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(), ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS)
        .map_err(|e| io::Error::new(io::Error::from(e).kind(), format!("Ricebox package {name}: {e}")))?);
    let meta = f.metadata()?;
    if !meta.is_file() || meta.len() > cap || size.is_some_and(|n| n != meta.len()) {
        return Err(bad(format!("Ricebox package {name}: wrong size or file type")));
    }
    Ok((f,meta))
}

fn whole(package: impl AsFd, name: &str, cap: u64, size: Option<u64>) -> io::Result<Vec<u8>> {
    let (f, meta) = opened(package, name, cap, size)?;
    let mut b = Vec::new();
    f.take(meta.len() + 1).read_to_end(&mut b)?;
    if b.len() as u64 != meta.len() { return Err(bad(format!("Ricebox package {name}: size changed"))); }
    Ok(b)
}

fn place(path: &str) -> io::Result<(&str, &str)> {
    let rest = path.strip_prefix('/').ok_or_else(|| bad("Ricebox index path is not absolute"))?;
    if rest.split('/').any(|p| matches!(p, "" | "." | "..") || p.contains('\0')) {
        return Err(bad(format!("Ricebox index invalid path: {path:?}")));
    }
    Ok(rest.rsplit_once('/').unwrap_or(("", rest)))
}

impl Root {
    /// `package/ricebox-index.json` is the **original** indexed artifact.
    /// `site/webroot/packs/` is the existing Web payload, not a duplicate.
    pub fn open(package: &Path, pin: &str) -> io::Result<Self> {
        if !valid_sha(pin) { return Err(bad("Ricebox package requires a valid baked-in index SHA-256")); }
        let package = fs::open(package, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW, Mode::empty())?;
        let bytes = whole(&package, "ricebox-index.json", META, None)?;
        if hex(&digest(&bytes)) != pin {
            return Err(bad("Ricebox package index SHA-256 mismatch"));
        }
        let raw: serde_json::Value = serde_json::from_slice(&bytes)?;
        if raw.get("fileCore").is_some() || raw.get("fileStore").is_some() {
            return Err(bad("Ricebox package requires the standard file owner"));
        }
        let index: Index = serde_json::from_value(raw)?;
        if index.name != "ricebox" || index.codec != "zstd" || !valid_sha(&index.sha256) ||
            index.version.is_empty() || index.files.iter().any(|f| f.size > MAX_FILE) {
            return Err(bad("Ricebox package unsupported index"));
        }
        Ok(Self {package, index})
    }

    pub fn info(&self) -> Installed {
        let i = &self.index;
        Installed { name: i.name.clone(), version: i.version.clone(), sha256: i.sha256.clone(),
            files: i.files.len() as u64, bytes: i.files.iter().map(|f| f.size).sum(),
            allocated: None, distro: None }
    }

    /// Populate a private, empty projection. It must not be executed until
    /// this returns successfully. The caller owns retirement of partial trees.
    pub fn project(&self, to: &Path) -> io::Result<()> {
        let i = &self.index;
        let mut dirs = i.dirs.iter().collect::<Vec<_>>();
        dirs.sort_by_key(|d| d.path.len());
        let mut names = BTreeSet::new();
        let directory_paths: BTreeSet<_> = dirs.iter().map(|d| d.path.as_str()).collect();
        for path in i.dirs.iter().map(|d| &d.path).chain(i.files.iter().map(|f| &f.path)).chain(i.links.iter().map(|l| &l.path)) {
            let (parent, _) = place(path)?;
            if !names.insert(path) || (!parent.is_empty() && !directory_paths.contains(&path[..parent.len()+1])) {
                return Err(bad(format!("Ricebox index invalid parent or duplicate: {path}")));
            }
        }
        if !names.contains(&"/usr/bin/sh".to_string()) {
            return Err(bad("Ricebox package has no canonical shell entry"));
        }
        let mut tree = Tree::open(to)?;
        for d in dirs {
            let (parent, name) = place(&d.path)?;
            // Tree always assures owner access in a private root. Reject a
            // path mode it cannot preserve, rather than silently widening it.
            if d.mode & 0o700 != 0o700 || d.mode & !0o1777 != 0 {
                return Err(bad(format!("Ricebox index unsupported directory mode: {}", d.path)));
            }
            tree.hold(parent)?;
            tree.dir(name, d.mode)?;
        }

        let mut entries = i.packs.iter().map(|_| BTreeMap::<usize, Vec<&Row>>::new()).collect::<Vec<_>>();
        for f in &i.files {
            if f.mode & !0o777 != 0 { return Err(bad(format!("Ricebox index unsupported file mode: {}",f.path))); }
            if f.len == 0 {
                if f.size != 0 || f.at != 0 { return Err(bad("Ricebox index invalid empty file")); }
                let (dir, name) = place(&f.path)?;
                tree.hold(dir)?;
                tree.file(name, f.mode, 0, &mut &[][..])?;
            } else {
                entries.get_mut(f.pack).ok_or_else(|| bad("Ricebox index pack out of range"))?
                    .entry(f.at).or_default().push(f);
            }
        }
        let workers = std::thread::available_parallelism().map_or(1, usize::from)
            .min(PACK_WORKERS).min(i.packs.len());
        if workers <= 1 {
            let mut decoder = decode::Decoder::new()?;
            for (p, rows) in i.packs.iter().zip(entries) {
                self.pack(&mut tree, &mut decoder, p, rows)?;
            }
        } else {
            // The complete name/parent check above makes destinations disjoint.
            // Start small packs before bulk writes. One worker owns each
            // pack for verification, decoding and creation. Join before
            // admitting a root.
            let mut jobs = i.packs.iter().zip(entries).collect::<Vec<_>>();
            jobs.sort_by_key(|(p, ranges)| p.bytes +
                ranges.values().map(|v| v[0].size).sum::<u64>());
            jobs.reverse(); // pop the smallest remaining pack
            let jobs = Mutex::new(jobs);
            let failed = AtomicBool::new(false);
            std::thread::scope(|scope| {
                let mut threads = Vec::new();
                for _ in 0..workers {
                    threads.push(std::thread::Builder::new().spawn_scoped(scope, || {
                        let mut tree = Tree::open(to)?;
                        let mut decoder = decode::Decoder::new()?;
                        while !failed.load(Ordering::Relaxed) {
                            let next = jobs.lock().map_err(|_| bad("Ricebox pack queue poisoned"))?.pop();
                            let Some((p, rows)) = next else { break; };
                            if let Err(e) = self.pack(&mut tree, &mut decoder, p, rows) {
                                failed.store(true, Ordering::Relaxed);
                                return Err(e);
                            }
                        }
                        Ok::<_, io::Error>(())
                    })?);
                }
                for t in threads { t.join().map_err(|_| bad("Ricebox pack worker panicked"))??; }
                Ok::<_, io::Error>(())
            })?;
        }
        // Targets are guest paths, never consulted by the host projector.
        for l in &i.links {
            let (dir, name) = place(&l.path)?;
            tree.hold(dir)?;
            tree.symlink(name, &l.target)?;
        }
        Ok(())
    }

    fn pack(&self, tree: &mut Tree, decoder: &mut decode::Decoder, p: &Pack, rows: Ranges<'_>) -> io::Result<()> {
        let expected = p.name.strip_suffix(".pack").filter(|s| valid_sha(s)).ok_or_else(|| bad("Ricebox index invalid pack name"))?;
        let b = whole(&self.package, &format!("site/webroot/packs/{}", p.name), MAX_PACK, Some(p.bytes))?;
        let mut end = rows.len().checked_mul(LINE).ok_or_else(|| bad("Ricebox pack digest table overflow"))?;
        let table = b.get(..end).ok_or_else(|| bad("Ricebox pack digest table is truncated"))?;
        if hex(&digest(table)) != expected {
            return Err(bad(format!("Ricebox pack {}: table SHA-256 mismatch", p.name)));
        }
        let mut clones_possible = true;
        for (line, (at, aliases)) in rows.into_iter().enumerate() {
            let first = aliases[0];
            if at != end || aliases.iter().any(|f| (f.len, f.raw, f.size) != (first.len, first.raw, first.size)) {
                return Err(bad(format!("Ricebox pack {}: inconsistent ranges",p.name)));
            }
            end = end.checked_add(first.len).ok_or_else(|| bad("Ricebox pack range overflow"))?;
            let bytes = b.get(at..end).ok_or_else(|| bad("Ricebox pack range is truncated"))?;
            if &digest(bytes)[..] != &table[line * LINE..(line + 1)* LINE] {
                return Err(bad(format!("Ricebox pack {}: range SHA-256 mismatch ({})", p.name, first.path)));
            }
            let raw = if first.raw { bytes } else {
                decoder.range(bytes, first.size)
                    .map_err(|e| bad(format!("Ricebox pack Zstandard {}: {e}", first.path)))?
            };
            if raw.len() as u64 != first.size {
                return Err(bad(format!("Ricebox pack invalid decoded length: {}", first.path)));
            }
            for (which, f) in aliases.into_iter().enumerate() {
                let (dir, name) = place(&f.path)?;
                tree.hold(dir)?;
                let cloned = if clones_possible && which > 0 && f.size >= CLONE_MIN {
                    let result = tree.reflink(&first.path[1..], name, f.mode)?;
                    clones_possible = result;
                    result
                } else { false };
                if !cloned { tree.file(name, f.mode, f.size, &mut BufReader::new(raw))?; }
            }
        }
        if end != b.len() { return Err(bad(format!("Ricebox pack {}: trailing bytes", p.name))); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{digest, hex};

    #[test]
    fn the_pack_digest_is_sha256_in_either_build() {
        assert_eq!(hex(&digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
