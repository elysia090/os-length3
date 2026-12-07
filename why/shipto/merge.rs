//! Taking in what changed on the Remote: the plan (file by file against
//! the base), and writing the Remote's side into the copy here, beside
//! what is in its way and never through a link.
use crate::text::names::is_git_name;
use crate::fs::hash::sha256;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use crate::Result;
use super::http::Client;
use super::local::{digest, Modes, Tree};


/// What taking in a remote tree means here.
#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    /// Paths to make what the Remote has (None: remove; Some(None): a folder).
    pub take: Vec<(String, Option<Option<String>>)>,
    /// Changed on both sides differently: theirs (the Remote's) takes the name, this device's goes beside it.
    pub both: Vec<(String, Option<String>)>,
}

pub fn plan(base: &Tree, here: &Tree, there: &Tree) -> Plan {
    let mut p = Plan::default();
    let paths: BTreeSet<&String> = base.keys().chain(here.keys()).chain(there.keys()).collect();
    for path in paths {
        let (b, l, r) = (base.get(path), here.get(path), there.get(path));
        if l == r || r == b {
            continue;
        }
        if l == b || (l.is_none() && r.is_some()) {
            // Only changed there; or removed here and changed there, where the change wins.
            p.take.push((path.clone(), r.cloned()));
        } else if let Some(Some(theirs)) = r {
            p.both.push((path.clone(), Some(theirs.clone())));
        }
        // Removed there but changed here: this device's stays, and is sent.
    }
    p
}

/// "dir/name (other device).ext" beside `path`: the Remote's, where something here is in its way.
pub fn beside(path: &str) -> String {
    beside_as(path, "other device", 1)
}

/// "dir/name (who).ext" beside `path`; the n'th such is "(who n)".
pub fn beside_as(path: &str, who: &str, n: u32) -> String {
    let (dir, file) = path.rsplit_once('/').map_or(("", path), |(d, f)| (d, f));
    let (stem, ext) = match file.rfind('.') {
        Some(i) if i > 0 => (&file[..i], &file[i..]),
        _ => (file, ""),
    };
    let name = if n > 1 { format!("{stem} ({who} {n}){ext}") } else { format!("{stem} ({who}){ext}") };
    if dir.is_empty() { name } else { format!("{dir}/{name}") }
}

/// This machine as a file's name can carry it: its host name, its letters, digits and . _ - alone.
pub fn device_tag() -> String {
    #[cfg(unix)]
    let raw = rustix::system::uname().nodename().to_string_lossy().into_owned();
    // In a browser the page names the device (its host gives WHY_DEVICE), as it has no host name.
    #[cfg(not(unix))]
    let raw = std::env::var("WHY_DEVICE").unwrap_or_default();
    tag_of(&raw)
}

pub(super) fn tag_of(raw: &str) -> String {
    let words: String = raw.chars().map(|c| if c.is_alphanumeric() || "._-".contains(c) { c } else { ' ' }).collect();
    let tag = words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect::<String>();
    if tag.is_empty() { "this device".into() } else { tag }
}

/// A path inside the repo; identify the first obstructing component, not just the top-level folder.
enum PlaceError<'a> { Blocked(&'a str), Other(String) }

impl PlaceError<'_> {
    fn message(self) -> String {
        match self {
            PlaceError::Blocked(path) => crate::tr!("{}: a part of the way is not a folder", "{}：途中がフォルダーではありません", path),
            PlaceError::Other(e) => e,
        }
    }
}

fn locate<'a>(dir: &Path, rel: &'a str) -> std::result::Result<PathBuf, PlaceError<'a>> {
    if rel.split('/').any(|p| p.is_empty() || p == "." || p == ".." || is_git_name(p)) {
        return Err(PlaceError::Other(crate::tr!("{}: cannot be written here", "{}：ここには書けません", rel)));
    }
    let mut at = dir.to_path_buf();
    let mut start = 0;
    for (i, _) in rel.match_indices('/') {
        at.push(&rel[start..i]);
        start = i + 1;
        let other = |e| PlaceError::Other(crate::tr!("{}: {}", "{}：{}", at.display(), e));
        match fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(PlaceError::Blocked(&rel[..i])),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => match fs::create_dir(&at) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !fs::symlink_metadata(&at).map_err(other)?.is_dir() { return Err(PlaceError::Blocked(&rel[..i])); }
                }
                Err(e) => return Err(other(e)),
            },
            Err(e) => return Err(other(e)),
        }
    }
    Ok(at.join(&rel[start..]))
}

pub(super) fn place(dir: &Path, rel: &str) -> Result<PathBuf> { locate(dir, rel).map_err(PlaceError::message) }

/// Try a numbered name by *creating* it. A prior check is only a shortcut for occupied names;
/// even another writer claiming the name immediately afterwards cannot be replaced.
pub(super) fn fresh_beside(dir: &Path, path: &str, who: &str, plan: &Plan,
    mut create: impl FnMut(&Path) -> std::io::Result<()>) -> Result<String> {
    for n in 1..=u32::MAX {
        let rel = beside_as(path, who, n);
        // Incoming canonical names, even a folder implicit in a later path, also have first claim.
        let needed = |p: &str| p == rel || p.strip_prefix(&rel).is_some_and(|rest| rest.starts_with('/'));
        if plan.take.iter().any(|(p, _)| needed(p)) || plan.both.iter().any(|(p, _)| needed(p)) { continue; }
        let at = place(dir, &rel)?;
        if fs::symlink_metadata(&at).is_ok() { continue; }
        match create(&at) {
            Ok(()) => return Ok(rel),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(crate::tr!("{}: {}", "{}：{}", at.display(), e)),
        }
    }
    Err(crate::tr!("{}: no free name", "{}：空いている名前がありません", path))
}

fn new_file(at: &Path, bytes: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    crate::fs::write::create(at, bytes, crate::fs::write::How { mode, ..crate::fs::write::How::RECORD })
}

/// Write `bytes` to `path` whole (device/fs/write.rs): never through what is already
/// there, since a program in a Prompt can plant a link at any name in the
/// repo, and writing through it would reach any file the person can write.
/// Durable before the base that records it is (set_base): a file the base
/// says came from the Remote but a crash took back would be sent as a change.
/// `mode`: an explicit mode, a plain file (Some(None)), or None to preserve this device's executable mode.
pub(super) fn write_file_as(path: &Path, bytes: &[u8], mode: Option<Option<u32>>) -> Result<()> {
    let was = fs::symlink_metadata(path);
    if was.as_ref().is_ok_and(|m| !m.is_file()) {
        return Err(crate::tr!("{}: something that is not a file is there", "{}：ファイルではないものがあります", path.display()));
    }
    let how = crate::fs::write::How { mode: mode.unwrap_or_else(|| was.as_ref().ok().and_then(executable_mode)), ..crate::fs::write::How::RECORD };
    crate::fs::write::replace(path, bytes, how).map_err(|e| crate::tr!("{}: {}", "{}：{}", path.display(), e))
}

/// Only an executable has a mode in a sync tree. Other files use this device's ordinary umask.
fn executable_mode(meta: &fs::Metadata) -> Option<u32> {
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        (mode & 0o111 != 0).then_some(mode)
    }
    #[cfg(not(unix))] { let _ = meta; None }
}

/// The modes the Remote changed and this device did not, for files whose bytes are as agreed: taken, as
/// a file changed there only is (bug: 0755 came back 0644 from the Remote, whose trees kept no modes).
pub(super) fn take_modes(dir: &Path, base: &Modes, here: &Modes, there: &Modes, tree: &Tree, p: &Plan, unseen: &super::local::Unseen<'_>) {
    let taken: BTreeSet<&String> = p.take.iter().map(|(path, _)| path).chain(p.both.iter().map(|(path, _)| path)).collect();
    let paths: BTreeSet<&String> = base.keys().chain(there.keys()).collect();
    for path in paths {
        let (b, l, r) = (base.get(path), here.get(path), there.get(path));
        if r == b || l != b || taken.contains(path) || unseen.affects(path) || !matches!(tree.get(path), Some(Some(_))) || crate::repo::derived::within_derived(dir, path) { continue; }
        #[cfg(unix)]
        if let Some(at) = place(dir, path).ok().filter(|at| fs::symlink_metadata(at).is_ok_and(|m| m.is_file())) {
            use std::os::unix::fs::PermissionsExt;
            let now = fs::metadata(&at).map(|m| m.permissions().mode() & 0o777).unwrap_or(0o644);
            let to = r.copied().unwrap_or(now & !0o111);
            let _ = fs::set_permissions(&at, fs::Permissions::from_mode(to));
        }
    }
}

/// Whether what is at `at` is still what the tree read said (None: nothing).
pub(super) fn still(at: &Path, expect: Option<&Option<String>>) -> bool {
    match (fs::symlink_metadata(at), expect) {
        (Err(_), None) => true,
        (Ok(m), Some(None)) => m.is_dir(),
        (Ok(m), Some(Some(sha))) if m.is_file() => digest(at, &m).as_ref() == Some(sha),
        _ => false,
    }
}

/// The Remote's bytes for the files one round writes, without a request for each: from a file here that has them
/// already (moved or copied: the same digest), else 64 at a time (POST /v1/blobs/read: one request, and one read
/// counted on the Remote), else one by one (GET: a file too large for a batch, or a Remote without the route).
/// Before, a repo of 3,000 files brought here was 3,000 requests, and a renamed file was brought again.
struct Bring<'a> {
    client: &'a Client,
    dir: &'a Path,
    /// A path here for each digest here.
    here: HashMap<&'a str, &'a str>,
    /// The digests to bring from the Remote, in the order they are written; those before `next` were asked for.
    wanted: Vec<&'a str>,
    next: usize,
    /// The last batch's bytes.
    got: HashMap<String, Vec<u8>>,
}

impl<'a> Bring<'a> {
    fn new(client: &'a Client, dir: &'a Path, here: &'a Tree, p: &'a Plan) -> Self {
        let here: HashMap<&str, &str> = here.iter().filter_map(|(path, sha)| sha.as_deref().map(|s| (s, path.as_str()))).collect();
        let mut seen = BTreeSet::new();
        let wanted = p.take.iter().filter_map(|(_, w)| w.as_ref()?.as_deref()).chain(p.both.iter().filter_map(|(_, t)| t.as_deref()))
            .filter(|s| !here.contains_key(s) && seen.insert(*s)).collect();
        Bring { client, dir, here, wanted, next: 0, got: HashMap::new() }
    }

    fn get(&mut self, sha: &str) -> Result<Vec<u8>> {
        use base64::Engine;
        if let Some(path) = self.here.get(sha) {
            // Only while it is still what its digest says (this round may have written over it already).
            if let Ok(b) = place(self.dir, path).and_then(|at| fs::read(at).map_err(|e| e.to_string())) {
                if sha256(&b) == sha { return Ok(b); }
            }
        }
        if !self.got.contains_key(sha) {
            if let Some(at) = self.wanted.get(self.next..).and_then(|rest| rest.iter().position(|s| *s == sha)) {
                let from = self.next + at;
                let chunk = &self.wanted[from..(from + 64).min(self.wanted.len())];
                self.next = from + chunk.len();
                self.got.clear();
                // Not answered (an older Remote, or it failed): each is asked for on its own, as before.
                if let Ok(v) = self.client.json("POST", "/v1/blobs/read", Some(serde_json::json!(chunk))) {
                    for (s, b64) in v.as_object().into_iter().flatten() {
                        let Some(bytes) = b64.as_str().and_then(|t| base64::engine::general_purpose::STANDARD.decode(t).ok()) else { continue };
                        // Only what its name says: a digest is the file's own proof.
                        if sha256(&bytes) == *s { self.got.insert(s.clone(), bytes); }
                    }
                }
            }
        }
        match self.got.get(sha) {
            Some(b) => Ok(b.clone()),
            None => self.client.blob(sha),
        }
    }
}

/// Write the Remote's side of `p` here. A file that cannot be written where
/// it is (a folder in its place, or a file where its folder would be) goes
/// beside; a path that changed here while this ran is left for the next round.
/// `modes`: the Remote's, when it keeps them; each file written takes its mode from them.
pub(super) fn apply(client: &Client, dir: &Path, here: &Tree, p: &Plan, modes: Option<&Modes>) -> Result<Vec<String>> {
    let mode_of = |path: &str| modes.map(|m| m.get(path).copied());
    let mut bring = Bring::new(client, dir, here, p);
    let mut aside = Vec::new();
    let put_beside = |path: &str, who: &str, bytes: &[u8], mode| {
        fresh_beside(dir, path, who, p, |at| new_file(at, bytes, mode))
    };
    // All children behind one obstruction are kept together in a fresh directory, never mixed into
    // an older fallback that might already contain entirely unrelated files.
    let mut moved_dirs: HashMap<&str, String> = HashMap::new();
    for (path, what) in &p.take {
        if crate::repo::derived::within_derived(dir, path) { continue; }
        let at = match locate(dir, path) {
            Ok(at) => at,
            Err(_) if what.is_none() => continue,
            Err(PlaceError::Blocked(block)) => {
                use std::collections::hash_map::Entry;
                let root = match moved_dirs.entry(block) {
                    Entry::Occupied(e) => e.into_mut(),
                    Entry::Vacant(e) => e.insert(fresh_beside(dir, block, "other device", p, |at| fs::create_dir(at))?),
                };
                let moved = format!("{root}{}", &path[block.len()..]);
                let at = place(dir, &moved)?;
                let bytes = what.as_ref().and_then(|sha| sha.as_deref()).map(|sha| bring.get(sha)).transpose()?;
                let create = |at: &Path| match &bytes {
                    Some(bytes) => new_file(at, bytes, mode_of(path).flatten()),
                    None => fs::create_dir(at),
                };
                match create(&at) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => { fresh_beside(dir, &moved, "other device", p, create)?; }
                    Err(e) => return Err(crate::tr!("{}: {}", "{}：{}", at.display(), e)),
                }
                aside.push(path.clone());
                continue;
            }
            Err(e) => return Err(e.message()),
        };
        if here.contains_key(path) && !still(&at, here.get(path)) {
            continue;
        }
        match what {
            None => {
                if let Ok(m) = fs::symlink_metadata(&at) {
                    if m.is_dir() { fs::remove_dir_all(&at) } else { fs::remove_file(&at) }.map_err(|e| e.to_string())?;
                }
            }
            Some(None) => {
                if fs::symlink_metadata(&at).is_err() {
                    fs::create_dir(&at).map_err(|e| e.to_string())?;
                }
            }
            Some(Some(sha)) => {
                let bytes = bring.get(sha)?;
                if write_file_as(&at, &bytes, mode_of(path)).is_err() {
                    put_beside(path, "other device", &bytes, mode_of(path).flatten())?;
                    aside.push(path.clone());
                }
            }
        }
    }
    for (path, theirs) in &p.both {
        let Some(sha) = theirs else { continue };
        let bytes = bring.get(sha)?;
        // The Remote's keeps the name (it got there first); this device's is kept beside it first, under
        // this device's name, so neither is lost if writing the other fails, and the name says whose it is everywhere.
        let at = place(dir, path)?;
        match fs::read(&at) {
            Ok(mine) => {
                let mode = fs::symlink_metadata(&at).ok().as_ref().and_then(executable_mode);
                put_beside(path, &device_tag(), &mine, mode)?;
                write_file_as(&at, &bytes, mode_of(path))?;
            }
            // Not a file here any more: the Remote's goes beside what is in its way.
            Err(_) => { put_beside(path, "other device", &bytes, mode_of(path).flatten())?; }
        }
        aside.push(path.clone());
    }
    Ok(aside)
}
