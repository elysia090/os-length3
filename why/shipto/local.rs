//! The copy here as the Remote would hold it: each file by its digest,
//! read again only when it changed, and what cannot travel, with why.

use crate::text::names::is_git_name;
use crate::fs::hash::sha256;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use super::connection::sync_dir;


#[derive(Debug, Default)]
pub struct Local {
    pub tree: Tree,
    /// Each file's mode where it has an execute bit (Modes).
    pub modes: Modes,
    /// sha -> where its bytes are (one place is enough).
    pub(super) files: BTreeMap<String, PathBuf>,
    /// Paths that are not sent, and why.
    pub unsynced: Vec<(String, String)>,
    pub bytes: u64,
    /// Every file digested, with what it looked like and its digest, for the stamps kept (stamps_save).
    read: Vec<(PathBuf, Stamp, String)>,
    /// Read whole, every file, no digest kept taken (local_tree_fresh).
    fresh: bool,
}

/// Locations that the scan could not represent. A remove of an ancestor also
/// removes its descendants; neither direction is evidence of a local edit.
pub(super) struct Unseen<'a>(BTreeSet<&'a str>);

impl Local {
    pub(super) fn unseen(&self) -> Unseen<'_> {
        Unseen(self.unsynced.iter().map(|(path, _)| path.as_str()).collect())
    }
}

impl Unseen<'_> {
    pub(super) fn is_empty(&self) -> bool { self.0.is_empty() }

    pub(super) fn affects(&self, path: &str) -> bool {
        if self.0.is_empty() { return false; }
        if self.0.contains("") || self.0.contains(path)
            || path.match_indices('/').any(|(i, _)| self.0.contains(&path[..i])) { return true; }
        // Find the first possible descendant, without walking all omitted paths for every file.
        let under = format!("{path}/");
        self.0.range::<str, _>((std::ops::Bound::Included(under.as_str()), std::ops::Bound::Unbounded))
            .next().is_some_and(|p| p.starts_with(&under))
    }
}

/// What a file looked like: its size, its time (ns) and its inode.
pub(super) type Stamp = (u64, i128, u64);

/// What a file's digest was when it was last read, by what it looked like then; by its path's bytes, which hash as
/// they are (a Path hashes part by part).
pub(super) type Seen = HashMap<std::ffi::OsString, (Stamp, String)>;
pub(super) fn seen() -> &'static Mutex<Seen> {
    static S: OnceLock<Mutex<Seen>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Each digests file as last read or written here: when it was written, and what it held after that line.
fn kept_as() -> &'static Mutex<HashMap<PathBuf, (i128, String)>> {
    static K: OnceLock<Mutex<HashMap<PathBuf, (i128, String)>>> = OnceLock::new();
    K.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn stamp(m: &fs::Metadata) -> Stamp {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (m.len(), m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128, m.ino())
    }
    #[cfg(not(unix))]
    {
        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i128);
        (m.len(), t, 0)
    }
}

/// A file's digest, read again only when its size, time or inode moved.
pub(super) fn digest(path: &Path, meta: &fs::Metadata) -> Option<String> {
    let s = stamp(meta);
    if let Some((was, sha)) = seen().lock().ok()?.get(path.as_os_str()) {
        if *was == s {
            return Some(sha.clone());
        }
    }
    let sha = read_digest(path)?;
    seen().lock().ok()?.insert(path.as_os_str().to_owned(), (s, sha.clone()));
    Some(sha)
}

/// A file's digest, read through a small buffer: a 16 MB file never lies whole in memory (in a browser, the core's
/// memory grows to what it once held and stays).
fn read_digest(path: &Path) -> Option<String> {
    crate::fs::hash::sha256_read(&mut fs::File::open(path).ok()?).ok().map(|(sha, _)| sha)
}

/// The repo directory as the Remote would hold it (its .git aside).
pub fn local_tree(dir: &Path) -> Local {
    let kept = stamps_file(dir);
    if let Some(f) = &kept { stamps_load(f); }
    let mut out = Local::default();
    walk(dir, "", &mut out);
    if let Some(f) = &kept { stamps_save(f, &out.read); }
    out
}

/// The same, every file read again whole: no digest kept from before is taken (what Free goes by last).
pub fn local_tree_fresh(dir: &Path) -> Local {
    let mut out = Local { fresh: true, ..Local::default() };
    walk(dir, "", &mut out);
    out
}

/// The files of `here` changed since `agreed` that hold a secret (device/secrets.rs), with what each holds: they stay here,
/// unsent. Only what changed is read (what is agreed is on the Remote already), and each content once: the verdict is
/// kept by its digest while this device's own secrets stay the same.
pub(super) fn secrets_held(here: &Local, agreed: &Tree, own: &[String]) -> Vec<(String, String)> {
    type Verdicts = (Vec<String>, HashMap<String, Option<String>>);
    static V: OnceLock<Mutex<Verdicts>> = OnceLock::new();
    let Ok(mut v) = V.get_or_init(|| Mutex::new((Vec::new(), HashMap::new()))).lock() else { return Vec::new() };
    // Another session, or too many kept: read afresh.
    if v.0 != own || v.1.len() > 4096 { *v = (own.to_vec(), HashMap::new()); }
    let mine: Vec<&str> = own.iter().map(String::as_str).collect();
    let mut held = Vec::new();
    for (p, sha) in here.tree.iter().filter(|(p, s)| agreed.get(*p) != Some(*s)).filter_map(|(p, s)| Some((p, s.as_ref()?))) {
        let Some(file) = here.files.get(sha) else { continue };
        let what = v.1.entry(sha.clone()).or_insert_with(|| fs::read(file).ok().and_then(|b| crate::device::secrets::found(&b, &mine)).map(|f| f.said()));
        if let Some(what) = what { held.push((p.clone(), what.clone())); }
    }
    held
}

/// A process that holds something in `dir`: a file or a folder in it open, mapped, or as its current
/// folder or root; it could write on into it by what it holds, whatever is done to its name. Said as
/// "pid N (its name)"; None when nothing does (or, off Linux, when this cannot be told: then None too).
pub fn held_open(dir: &Path) -> Option<String> {
    let me = crate::pid().to_string();
    let inside = |p: &Path| p.starts_with(dir);
    for e in fs::read_dir("/proc").ok()?.flatten() {
        let pid = e.file_name().to_string_lossy().into_owned();
        if pid == me || !pid.bytes().all(|b| b.is_ascii_digit()) { continue; }
        let at = e.path();
        let mut holds = ["cwd", "root"].iter().any(|l| fs::read_link(at.join(l)).is_ok_and(|t| inside(&t)));
        if !holds {
            holds = fs::read_dir(at.join("fd")).into_iter().flatten().flatten().any(|f| fs::read_link(f.path()).is_ok_and(|t| inside(&t)));
        }
        if !holds {
            // A mapped file shows by its path, last on its line.
            holds = fs::read_to_string(at.join("maps")).is_ok_and(|m| m.lines().any(|l| l.split_whitespace().nth(5).is_some_and(|p| inside(Path::new(p)))));
        }
        if holds {
            let name = fs::read_to_string(at.join("comm")).unwrap_or_default();
            return Some(format!("pid {pid} ({})", name.trim()));
        }
    }
    None
}

/// Where the digests of a repo copy are kept between runs, as git keeps its
/// index: by each file's size, time and inode, so why (a new process each
/// time) reads again only what changed instead of every byte of every repo.
/// They are what sync last read, so they are kept with sync's other records.
/// Only copies this OS holds are kept for.
fn stamps_file(dir: &Path) -> Option<PathBuf> {
    let (data, repos) = (crate::fs::paths::data_dir(), crate::fs::paths::repos_dir());
    if !(dir.starts_with(data) || dir.starts_with(repos)) { return None; }
    // Where they were kept before (cache/digests): nothing reads it now.
    let old = data.join("cache");
    if old.join("digests").is_dir() { let _ = fs::remove_dir_all(old.join("digests")); let _ = fs::remove_dir(&old); }
    Some(sync_dir().join("digests").join(&sha256(dir.to_string_lossy().as_bytes())[..16]))
}

/// Take in kept digests. A file changed within the same moment the stamps
/// were written may look unchanged (a coarse clock), so, as git does with a
/// racily clean index, those are read again.
fn stamps_load(file: &Path) {
    let Ok(text) = fs::read_to_string(file) else { return };
    let mut lines = text.lines();
    let Some(written) = lines.next().and_then(|l| l.parse::<i128>().ok()) else { return };
    if let (Ok(mut k), Some((_, body))) = (kept_as().lock(), text.split_once('\n')) { k.insert(file.to_path_buf(), (written, body.to_string())); }
    let Ok(mut map) = seen().lock() else { return };
    for line in lines {
        let mut w = line.splitn(5, ' ');
        let (Some(len), Some(t), Some(ino), Some(sha), Some(path)) = (w.next(), w.next(), w.next(), w.next(), w.next()) else { continue };
        let (Ok(len), Ok(t), Ok(ino)) = (len.parse::<u64>(), t.parse::<i128>(), ino.parse::<u64>()) else { continue };
        if t >= written - 2_000_000_000 { continue; }
        map.entry(path.into()).or_insert(((len, t, ino), sha.to_string()));
    }
}

/// Keep the digests of the files just read: exactly these, so what is gone is forgotten.
fn stamps_save(file: &Path, read: &[(PathBuf, Stamp, String)]) {
    use std::fmt::Write;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128);
    let mut body = String::with_capacity(read.len() * 128);
    let mut newest = i128::MIN;
    for (p, (len, t, ino), sha) in read {
        let path = p.to_string_lossy();
        if path.contains('\n') { continue; }
        newest = newest.max(*t);
        let _ = writeln!(body, "{len} {t} {ino} {sha} {path}");
    }
    // The same digests, none of them too close to when they were written to be trusted: nothing to write
    // (each look would otherwise write it again, and a browser keep and tell every tab of it each time).
    if let Ok(k) = kept_as().lock() {
        if k.get(file).is_some_and(|(written, was)| *was == body && newest < written - 2_000_000_000) { return; }
    }
    if let Ok(mut k) = kept_as().lock() { k.insert(file.to_path_buf(), (now, body.clone())); }
    let text = format!("{now}\n{body}");
    let Some(dir) = file.parent() else { return };
    if fs::create_dir_all(dir).is_err() { return; }
    // Not kept, the next run reads those files again: work lost, nothing wrong.
    let _ = crate::fs::write::replace(file, text.as_bytes(), crate::fs::write::How::CACHE);
}

pub(super) fn walk(dir: &Path, prefix: &str, out: &mut Local) {
    let unreadable = || (prefix.to_owned(), crate::tr!("a folder that cannot be listed", "一覧を読めないフォルダー"));
    let Ok(entries) = fs::read_dir(dir) else { out.unsynced.push(unreadable()); return; };
    let mut empty = true;
    let mut incomplete = false;
    for e in entries {
        let Ok(e) = e else { incomplete = true; continue };
        let name = e.file_name().to_string_lossy().into_owned();
        // A file this OS is writing is not the repo's yet.
        if crate::fs::write::is_temporary(&name) {
            continue;
        }
        empty = false;
        let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        if is_git_name(&name) {
            out.unsynced.push((rel, crate::tr!("git history", "git の履歴")));
            continue;
        }
        // Its own, not what a link names (as lstat), asked of the folder listed rather than by the whole path again.
        let Ok(meta) = e.metadata() else {
            out.unsynced.push((rel, crate::tr!("an entry that cannot be read", "読めない項目")));
            continue;
        };
        let path = e.path();
        if meta.file_type().is_symlink() {
            out.unsynced.push((rel, crate::tr!("a link", "リンク")));
        } else if meta.is_dir() {
            // Made from the repo's own files (prompt/writes.rs): not the repo's to send, nor what keeps it here.
            if crate::repo::derived::derived(dir, &name, &path) { continue; }
            walk(&path, &rel, out);
        } else if meta.is_file() {
            if meta.len() > BLOB_LIMIT {
                out.unsynced.push((rel, crate::tr!("File exceeds 16 MB", "16 MB を超えるファイル")));
                continue;
            }
            let sha = if out.fresh { read_digest(&path) } else { digest(&path, &meta) };
            let Some(sha) = sha else { out.unsynced.push((rel, crate::tr!("a file that cannot be read", "読めないファイル"))); continue };
            out.bytes += meta.len();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = meta.permissions().mode() & 0o777;
                if mode & 0o111 != 0 { out.modes.insert(rel.clone(), mode); }
            }
            out.read.push((path.clone(), stamp(&meta), sha.clone()));
            out.files.insert(sha.clone(), path);
            out.tree.insert(rel, Some(sha));
        } else {
            out.unsynced.push((rel, crate::tr!("a special file", "特殊なファイル")));
        }
    }
    if incomplete { out.unsynced.push(unreadable()); }
    else if empty && !prefix.is_empty() {
        out.tree.insert(prefix.to_string(), None);
    }
}

pub const BLOB_LIMIT: u64 = 16 << 20;

/// The modes of `tree`'s files only.
pub(crate) fn modes_for(tree: &Tree, modes: &Modes) -> Modes {
    modes.iter().filter(|(p, _)| matches!(tree.get(*p), Some(Some(_)))).map(|(p, m)| (p.clone(), *m)).collect()
}

/// Beside a tree, each file's mode where it has an execute bit: path -> its permission bits (0o755). A path
/// not in it is a plain file. The Remote keeps the same beside each draft and commit (DESIGN.md §6, "A file's mode").
pub type Modes = BTreeMap<String, u32>;

pub type Tree = BTreeMap<String, Option<String>>;

