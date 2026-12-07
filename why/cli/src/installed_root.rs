//! The native CLI's root selection. The local distribution pins its indexed
//! payload in the binary before it is shipped. An ordinary legacy/desktop
//! build still uses the installed native roots it was built to manage.

use crate::say::out::{Error, Result};
use std::path::{Path, PathBuf};
use why_core::{roots, tr};

pub const PIN: Option<&str> = if cfg!(target_os = "linux") {
    option_env!("WHY_PACKAGED_RICEBOX_INDEX")
} else { None };

pub(super) struct Selected {
    pub root: PathBuf,
    pub about: roots::Installed,
    #[cfg(target_os = "linux")]
    _view: Option<View>,
}

impl Selected {
    pub fn held(root: PathBuf, about: roots::Installed) -> Self {
        Self { root, about, #[cfg(target_os = "linux")] _view: None }
    }
}

/// Never guess a different root if the package has been moved or damaged.
fn broken(e: std::io::Error) -> Error {
    Error::Refused(tr!("Bundled Ricebox: {}. Restore the local WHY package (no network root fallback)", "同梱Ricebox：{}。ローカルWHY配布物を元に戻してください（ネットからrootを補いません）", e))
}

#[cfg(target_os = "linux")]
fn packaged(pin: &str) -> Result<ricebox::indexed::Root> {
    let exe = std::env::current_exe().map_err(broken)?;
    let package = exe.parent().ok_or_else(|| Error::Refused("No local WHY package path".into()))?;
    ricebox::indexed::Root::open(package, pin).map_err(broken)
}

pub fn declared(data: &Path) -> Result<Option<roots::Installed>> {
    #[cfg(target_os = "linux")]
    if let Some(pin) = PIN { return Ok(Some(packaged(pin)?.info())); }
    Ok(roots::current(data).map(|(_, about)| about))
}

pub fn packaged_choice(data: &Path, required: Option<&str>) -> Result<Option<Selected>> {
    #[cfg(target_os = "linux")]
    if let Some(pin) = PIN {
        let source = packaged(pin)?;
        let about = source.info();
        if required.is_some_and(|sha| sha != about.sha256) {
            return Err(Error::Refused(tr!("The execution asks for a different root than this local WHY package pins",
                "実行指定のrootがこのローカルWHY配布物の固定rootと異なります")));
        }
        if ["RICEBOX_MUK", "RICEBOX_PROMPT"].iter().any(|key| std::env::var_os(key).is_some()) {
            return Err(Error::Refused(tr!("The local WHY package uses its own Muk and terminal companion",
                "ローカルWHY配布物は同梱のMukと端末用プログラムを使います")));
        }
        let view = View::make(data).map_err(broken)?;
        let held = view.0.join(&about.sha256);
        let root = held.join("root");
        std::fs::create_dir_all(&root).map_err(broken)?;
        source.project(&root).map_err(broken)?;
        // The Prompt's existing registration admits only a complete root.
        // Publish its normal receipt after all pack ranges were authenticated.
        // This private view is never an installed-root selection or a cache.
        let receipt = serde_json::to_vec(&about).map_err(|e| broken(e.into()))?;
        std::fs::write(held.join("installed.json"), receipt).map_err(broken)?;
        return Ok(Some(Selected { root, about, _view: Some(view) }));
    }
    let _ = (data, required);
    Ok(None)
}

/// No projection is reused as input: a stale derived tree cannot hide bad
/// package bytes. This short-lived tree is distinct from the user's files.
#[cfg(target_os = "linux")]
struct View(PathBuf);

#[cfg(target_os = "linux")]
impl View {
    fn make(data: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        use std::time::{SystemTime, UNIX_EPOCH};
        let base = data.join("packaged-root-work");
        why_core::fs::write::private_dir(&base)?;
        let start = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let dir = base.join(format!(".run-{}-{start}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir))
    }
}

#[cfg(target_os = "linux")]
impl Drop for View {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}
