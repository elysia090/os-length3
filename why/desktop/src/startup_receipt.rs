// Opt-in compile-time probe for disposable Windows startup qualification runners.
// The ordinary desktop does not contain this module or open the receipt file.
use std::{
    fs::OpenOptions,
    io::Write,
    panic::{self, PanicHookInfo},
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};

const MAIN: &str = "why/desktop/src/main.rs";
static BUILDER_ERROR: OnceLock<&'static str> = OnceLock::new();

pub(super) fn builder_error(kind: &'static str) {
    let _ = BUILDER_ERROR.set(kind);
}

fn source(file: &str, main_file: &str) -> String {
    if file == main_file {
        return MAIN.to_owned();
    }
    let file = file.replace('\\', "/");
    // Emit only source paths relative to the workspace or the pinned runtime crate / Rust library.
    for root in [
        "tauri-2.12.7/src/",
        "tauri-runtime-2.12.4/src/",
        "tauri-runtime-wry-2.12.5/src/",
        "wry-0.57.1/src/",
        "tao-0.37.2/src/",
        "library/std/src/",
        "library/core/src/",
    ] {
        let tail = file
            .strip_prefix(root)
            .or_else(|| file.split_once(&format!("/{root}")).map(|(_, tail)| tail));
        if let Some(tail) = tail.filter(|tail| {
            tail.len() <= 120
                && tail.ends_with(".rs")
                && tail.split('/').all(|part| {
                    !part.is_empty()
                        && part != "."
                        && part != ".."
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                })
        }) {
            return format!("{root}{tail}");
        }
    }
    "-".to_owned()
}

fn category(source: &str, message: &str, builder: Option<&'static str>) -> &'static str {
    if source == MAIN {
        return builder.unwrap_or("rust-panic");
    }
    // Tauri 2.12.7 handles Ready by calling setup before our app's setup hook.
    // Interpret only stable prefixes at that pinned source site; never copy the error text.
    if source == "tauri-2.12.7/src/app.rs" {
        if let Some(error) = message.strip_prefix("Failed to setup app: ") {
            if error.starts_with("runtime error: failed to create webview: WebView2 error:") {
                return "tauri-webview2";
            }
            if error.starts_with("runtime error: failed to create webview:") {
                return "tauri-create-webview";
            }
            if error.starts_with("runtime error: failed to create window") {
                return "tauri-create-window";
            }
            return "tauri-ready-setup";
        }
    }
    "rust-panic"
}

// The pinned webview2-com 0.39.1 / windows-result 0.4.1 display frame contains
// a typed HRESULT before the private message. Never read the message suffix.
fn webview_hresult(message: &str) -> Option<u32> {
    let (hex, _) = message
        .strip_prefix(concat!(
            "Failed to setup app: runtime error: failed to create webview: ",
            "WebView2 error: WindowsError(Error { code: HRESULT(0x",
        ))?
        .split_once("), message: ")?;
    if hex.len() != 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .filter(|code| *code >= 0x8000_0000)
}

pub(super) fn install(main_file: &'static str) {
    let Some(path) = std::env::var_os("WHY_STARTUP_RECEIPT") else {
        return;
    };
    let Ok(mut file) = OpenOptions::new().create_new(true).write(true).open(path) else {
        return;
    };
    if writeln!(file, "armed\t{}", std::process::id()).is_err() {
        return;
    }
    let recorded = AtomicBool::new(false);
    panic::set_hook(Box::new(move |info: &PanicHookInfo<'_>| {
        if recorded.swap(true, Ordering::Relaxed) {
            return;
        }
        let message = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or_default();
        let (source, line, column) = info.location().map_or_else(
            || ("-".to_owned(), 0, 0),
            |site| (source(site.file(), main_file), site.line(), site.column()),
        );
        let kind = category(&source, message, BUILDER_ERROR.get().copied());
        let hresult = (kind == "tauri-webview2")
            .then(|| webview_hresult(message))
            .flatten()
            .map_or_else(|| "-".to_owned(), |code| format!("0x{code:08x}"));
        let row = format!("panic\t{kind}\t{source}\t{line}\t{column}\t{hresult}\n");
        // File has no userspace buffer; these records outlive an ordinary Rust abort.
        let _ = (&file).write_all(row.as_bytes());
    }));
}
