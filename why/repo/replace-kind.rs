//! A Prompt's file↔folder replacement is one operation. Stage the entire new subtree
//! before touching the old one; never persist the intermediate removal as a separate browser call.
use super::{io_error, is_git_name, shown, tr, Repos, Result};
use base64::Engine;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Paths are relative to a replacement root. The empty path names the root itself.
#[derive(serde::Deserialize)]
pub struct Shape { pub previous: Vec<String>, pub dirs: Vec<String>, pub files: Vec<(String, String)> }

fn plain(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(|part| !part.is_empty() && !part.contains('\\')
        && !is_git_name(part) && matches!(Path::new(part).components().next(), Some(Component::Normal(_))))
}

fn build(root: &Path, shape: &Shape) -> Result<()> {
    let bad = || tr!("Invalid Prompt replacement tree", "Prompt の置換ツリーが無効です");
    let dir = shape.dirs.iter().any(String::is_empty);
    if !dir && (!shape.dirs.is_empty() || shape.files.len() != 1 || !shape.files[0].0.is_empty()) { return Err(bad()); }
    for path in &shape.dirs {
        if !path.is_empty() && !plain(path) { return Err(bad()); }
        fs::create_dir_all(root.join(path)).map_err(|e| io_error(path, &e))?;
    }
    for (path, text) in &shape.files {
        if path.is_empty() == dir || (!path.is_empty() && !plain(path)) { return Err(bad()); }
        let bytes = base64::engine::general_purpose::STANDARD.decode(text).map_err(|_| bad())?;
        let at = if path.is_empty() { root.to_owned() } else { root.join(path) };
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&at).map_err(|e| io_error(path, &e))?;
        f.write_all(&bytes).and_then(|_| f.sync_all()).map_err(|e| io_error(path, &e))?;
    }
    Ok(())
}

/// A replay after commit but before journal removal acknowledges an identical tree. It
/// never removes or overwrites a same-kind target edited in the meantime, nor follows links.
fn same(a: &Path, b: &Path) -> io::Result<bool> {
    let (x, y) = (a.symlink_metadata()?, b.symlink_metadata()?);
    if x.is_file() && y.is_file() { return Ok(x.len() == y.len() && fs::read(a)? == fs::read(b)?); }
    if !x.is_dir() || !y.is_dir() { return Ok(false); }
    let names = |p: &Path| -> io::Result<std::collections::BTreeSet<_>> {
        fs::read_dir(p)?.map(|r| r.map(|e| e.file_name())).collect()
    };
    let left = names(a)?;
    if left != names(b)? { return Ok(false); }
    for n in left { if !same(&a.join(&n), &b.join(&n))? { return Ok(false); } }
    Ok(true)
}

/// Only names the guest actually saw can disappear. An omitted file, a new
/// child placed by a peer, a link, or git metadata keeps the entire old tree.
fn represented(path: &Path, rel: &str, seen: &HashSet<&str>) -> io::Result<bool> {
    if !seen.contains(rel) { return Ok(false); }
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() { return Ok(meta.is_file()); }
    for item in fs::read_dir(path)? {
        let e = item?;
        let name = e.file_name();
        let Some(name) = name.to_str() else { return Ok(false); };
        let sub = if rel.is_empty() { name.into() } else { format!("{rel}/{name}") };
        if is_git_name(name) || !represented(&e.path(), &sub, seen)? { return Ok(false); }
    }
    Ok(true)
}

// Reserve a container outside every repo; an unrelated file or another writer's
// stage is never cleaned up to make room. All renames stay on the same filesystem.
fn stage(root: &Path) -> io::Result<PathBuf> {
    static N: AtomicU64 = AtomicU64::new(0);
    loop {
        let at = root.join(format!(".why-prompt-{}-{}", crate::pid(), N.fetch_add(1, Ordering::Relaxed)));
        match fs::create_dir(&at) { Ok(()) => return Ok(at), Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}, Err(e) => return Err(e) }
    }
}

impl Repos {
    pub fn replace_kind(&self, repo: &str, relative: &str, shape: Shape) -> Result<()> {
        if !plain(relative) { return Err(tr!("Invalid Prompt replacement path", "Prompt の置換パスが無効です")); }
        let (parent, name) = relative.rsplit_once('/').unwrap_or(("", relative));
        let target = self.inside(repo, parent)?.join(name);
        let at = shown(repo, relative);
        let err = |e: io::Error| io_error(&at, &e);
        let stage = stage(&self.root).map_err(err)?;
        let new = stage.join("new");
        let old = stage.join("old");
        let applied = (|| {
            build(&new, &shape)?;
            let target_meta = target.symlink_metadata().map_err(err)?;
            if target_meta.is_dir() == new.is_dir() {
                if same(&target, &new).map_err(err)? { return Ok(()); }
                return Err(tr!("{} changed since the replacement", "{} は置換後に変更されました", at));
            }
            if !represented(&target, "", &shape.previous.iter().map(String::as_str).collect()).map_err(err)? {
                return Err(tr!("{} contains entries the Prompt did not copy", "{} には Prompt がコピーしていない項目があります", at));
            }
            // Swap in one operation where supported. Both names continue to exist across a crash.
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            {
                use rustix::{fs::{renameat_with, RenameFlags, CWD}, io::Errno};
                match renameat_with(CWD, &new, CWD, &target, RenameFlags::EXCHANGE) {
                    Ok(()) => return Ok(()),
                    Err(Errno::NOSYS | Errno::INVAL | Errno::NOTSUP) => {},
                    Err(e) => return Err(err(e.into())),
                }
            }
            // On the browser this whole call is committed in one IndexedDB transaction.
            // On every host retain the old subtree until the fully written replacement is installed.
            crate::fs::write::rename_new(&target, &old).map_err(err)?;
            if let Err(e) = crate::fs::write::rename_new(&new, &target) {
                let install = err(e);
                return match crate::fs::write::rename_new(&old, &target) {
                    Ok(()) => Err(install),
                    Err(restore) => Err(format!("{install}; the previous tree is at {}: {restore}", old.display())),
                };
            }
            Ok(())
        })();
        // Never erase the backup after a failed rollback (another process may have claimed target).
        if applied.is_ok() || matches!(old.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound) {
            let _ = fs::remove_dir_all(&stage);
        }
        applied
    }
}
