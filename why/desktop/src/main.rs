// The webview reaches the host only through these named commands. Nothing
// here reads or writes outside the OS's own data directory, and every one of
// them is what `why` does on the command line, through the same core.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use why_core::api;

#[cfg(all(windows, feature = "diagnostic-startup-receipt"))]
mod startup_receipt;
mod owners;
// The data directory, for what only a Unix has here: one app at a time (device/desktop.rs), and SSH's card.
#[cfg(unix)]
use why_core::fs::paths;

#[cfg(target_os = "linux")]
mod shells;
/// Elsewhere a Prompt on the root is not there yet; the commands say so.
#[cfg(not(target_os = "linux"))]
mod shells {
    fn not_here() -> String { why_core::tr!("A Prompt on the root is Linux only for now", "root の Prompt はいま Linux だけです") }
    #[derive(Default)]
    pub struct Shells;
    #[tauri::command] pub fn prompt_open(_repo: String) -> Result<u32, String> { Err(not_here()) }
    #[tauri::command] pub fn prompt_input(_id: u32, _text: String) -> Result<(), String> { Err(not_here()) }
    #[tauri::command] pub fn prompt_interrupt(_id: u32) -> Result<(), String> { Err(not_here()) }
    #[tauri::command] pub fn prompt_held(_id: u32) -> Result<Option<why_core::prompt::running::Held>, String> { Ok(None) }
    #[tauri::command] pub fn prompt_close(_id: u32) -> Result<why_core::prompt::running::Stopped, String> { Err(not_here()) }
    #[tauri::command] pub fn root_status() -> Option<()> { None }
    #[derive(serde::Serialize)]
    pub struct Native { native: bool, why: String }
    #[tauri::command] pub async fn root_native() -> Native { Native { native: false, why: why_core::tr!("A Prompt runs on the root on Linux only; here it runs translated, as in a browser", "root の上で Prompt が動くのは Linux だけです。ここではブラウザと同じく翻訳して動きます") } }
    #[tauri::command] pub async fn root_list(_path: String) -> Result<Vec<()>, String> { Err(not_here()) }
    #[tauri::command] pub async fn root_fetch() -> Result<(), String> { Err(not_here()) }
    #[tauri::command] pub async fn root_use(_id: String) -> Result<(), String> { Err(not_here()) }
    impl Shells { pub fn open_repos(&self) -> Vec<String> { Vec::new() } }
}

// Every command a page sends goes to the core's one dispatcher (why/api/), the same one a browser runs
// built for the web: the app adds only what a host does around it. A command without `async` runs on the
// window's own thread (Tauri 2), and the window draws nothing until it returns, so only writes run there,
// which keeps two writes in the order the page sent them; the rest (walks of the disk, the network) run off it.

/// A command of the core's, by name, with its arguments; what lets a repo go or renames it is told which repos a
/// Prompt has open.
#[tauri::command]
async fn core(app: tauri::AppHandle, name: String, args: serde_json::Value) -> Result<serde_json::Value, String> {
    let writes = api::WRITES.contains(&name.as_str());
    let at_dispatch = app.clone();
    let answer = move || {
        let mut args = args;
        if matches!(name.as_str(), "space" | "free" | "repo_rename" | "repo_delete") {
            let native = tauri::Manager::state::<shells::Shells>(&at_dispatch).open_repos();
            owners::include(&mut args, native)?;
        }
        Ok(api::answer(&name, &args))
    };
    if writes {
        let (tx, rx) = std::sync::mpsc::channel();
        app.run_on_main_thread(move || { let _ = tx.send(answer()); }).map_err(|e| e.to_string())?;
        return rx.recv().map_err(|e| e.to_string())?;
    }
    tauri::async_runtime::spawn_blocking(answer).await.map_err(|e| e.to_string())?
}

/// Sign in: the core gets the code and checks the page is the Remote's own; the app opens it in the browser.
#[tauri::command]
async fn remote_login_start(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let code = tauri::async_runtime::spawn_blocking(|| api::call("remote_login_start", &serde_json::json!({"client": "length3-app"})))
        .await.map_err(|e| e.to_string())??;
    use tauri_plugin_opener::OpenerExt;
    // Not opened (no browser to hand it to): the page shows the code and its address to open by hand.
    if let Some(page) = code["verification_uri_complete"].as_str() {
        if let Ok(mut last) = signing_page().lock() { *last = Some(page.to_string()); }
        let _ = app.opener().open_url(page, None::<&str>);
    }
    Ok(code)
}

/// The page the last sign-in opened (the Remote's own, as the core checked it): opened again, never another.
fn signing_page() -> &'static std::sync::Mutex<Option<String>> {
    static PAGE: std::sync::OnceLock<std::sync::Mutex<Option<String>>> = std::sync::OnceLock::new();
    PAGE.get_or_init(|| std::sync::Mutex::new(None))
}

/// The browser closed, or the tab lost: the same sign-in's page, opened again (its code still waits).
#[tauri::command]
fn remote_login_reopen(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let page = signing_page().lock().ok().and_then(|p| p.clone())
        .ok_or_else(|| why_core::tr!("No sign-in is waiting", "待っているサインインはありません"))?;
    app.opener().open_url(page, None::<&str>).map_err(|e| e.to_string())
}

/// Back from the browser (a sign-in approved there): the app's window forward, so the person is where they began.
#[tauri::command]
fn window_forward(app: tauri::AppHandle) {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("main") { let _ = w.unminimize(); let _ = w.show(); let _ = w.set_focus(); }
}

/// The plan's page, Checkout for `tier` (`checkout`) or the portal (`portal`; with a tier, at the step that
/// changes to it), as the Remote makes it for this account, opened in the browser. Only Stripe's page or the
/// Remote's own is opened (account::plan_page).
#[tauri::command]
async fn plan_open(app: tauri::AppHandle, kind: String, tier: Option<String>) -> Result<(), String> {
    let url = tauri::async_runtime::spawn_blocking(move || api::call("plan_page", &serde_json::json!({"kind": kind, "tier": tier})))
        .await.map_err(|e| e.to_string())??;
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_url(url.as_str().unwrap_or_default(), None::<&str>).map_err(|e| e.to_string())
}

/// What only the browser can do, where the passkeys are (`ask`: Remote's Sign-in, or `repo` turned off or
/// discarded), opened there on the Remote's own app (account::app_page); the window hears how it went when it
/// comes back.
#[tauri::command]
async fn app_open(app: tauri::AppHandle, ask: String, repo: Option<String>) -> Result<(), String> {
    let url = tauri::async_runtime::spawn_blocking(move || api::call("app_page", &serde_json::json!({"ask": ask, "repo": repo})))
        .await.map_err(|e| e.to_string())??;
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_url(url.as_str().unwrap_or_default(), None::<&str>).map_err(|e| e.to_string())
}

/// Network and file walks run off the window's thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

// ---- SSH into this device's Prompts (why/ssh/; the listener is why's) ----

/// This device's SSH as its card shows it (core ssh::Here): whether it listens, who may connect, where each repo is
/// reached, its host key and how many keys are let in. Worked out here; none of it goes to the Remote.
#[cfg(unix)]
fn ssh_now() -> serde_json::Value {
    serde_json::to_value(why_core::ssh::here(&paths::data_dir())).unwrap_or_default()
}

#[cfg(not(unix))]
fn ssh_now() -> serde_json::Value {
    serde_json::json!({"on": false, "scope": "device", "destinations": [], "bound": [], "keys": 0})
}

#[tauri::command]
async fn ssh_here() -> Result<serde_json::Value, String> {
    blocking(|| Ok(ssh_now())).await
}

/// Turn it on (to `scope`: "device", this device only, or "network", the same network's PCs too; none: the one kept)
/// or off, as `why address ssh on|off` does, by the why beside the app: the same listener, kept by why in the background
/// whether or not the app stays open, and the same checks (a key in .authorized_keys first).
#[tauri::command]
async fn ssh_set(on: bool, scope: Option<String>) -> Result<serde_json::Value, String> {
    blocking(move || {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut args = vec!["address", "ssh", if on { "on" } else { "off" }];
        if on { if let Some(s) = scope.as_deref().filter(|s| matches!(*s, "device" | "network")) { args.push(s); } }
        args.push("--json");
        let out = std::process::Command::new(why_core::prompt::running::why_path(&exe)).args(&args)
            .stdin(std::process::Stdio::null()).output()
            .map_err(|e| why_core::tr!("Could not start why: {}", "why を起動できませんでした：{}", e))?;
        if !out.status.success() {
            let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
            return Err(v["error"]["message"].as_str().map(String::from).unwrap_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_string()));
        }
        Ok(ssh_now())
    }).await
}

// ---- one app on a device, and why app (why/device/desktop.rs) ----

/// What the app answers why on its socket: it is here; its window forward; its window closed, as its close
/// button closes it (the last window closed, the app ends as it always does).
#[cfg(unix)]
fn answer(app: &tauri::AppHandle, word: &str) -> String {
    use tauri::Manager;
    let window = app.get_webview_window("main");
    match (word, window) {
        ("here", _) => "here",
        ("show", Some(w)) => { let _ = w.unminimize(); let _ = w.show(); let _ = w.set_focus(); "shown" }
        ("show", None) => "here",
        ("close", Some(w)) => { let _ = w.close(); "closing" }
        ("close", None) => { app.exit(0); "closing" }
        _ => "?",
    }.to_string()
}

fn main() {
    #[cfg(all(windows, feature = "diagnostic-startup-receipt"))]
    startup_receipt::install(file!());
    // One app on a device: one started while another is open brings that one forward and ends. A data
    // directory that cannot hold the lock still opens the app, only why app cannot find it.
    #[cfg(unix)]
    let held = match why_core::device::desktop::hold(&paths::data_dir()) {
        Ok(Some(h)) => Some(h),
        Ok(None) => {
            // The one open may be a moment from answering (it has just taken the lock).
            for _ in 0..50 {
                if why_core::device::desktop::ask(&paths::data_dir(), "show").is_some() { break; }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            return;
        }
        Err(_) => None,
    };
    let startup = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(shells::Shells::default())
        .setup(move |app| {
            #[cfg(unix)]
            if let Some(h) = held {
                let app = app.handle().clone();
                std::thread::spawn(move || h.serve(|word| answer(&app, word)));
            }
            #[cfg(not(unix))]
            let _ = app;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            core, remote_login_start, remote_login_reopen, window_forward, plan_open, app_open,
            shells::prompt_open, shells::prompt_input, shells::prompt_interrupt, shells::prompt_held, shells::prompt_close,
            shells::root_status, shells::root_native, shells::root_list, shells::root_fetch, shells::root_use, ssh_here, ssh_set
        ])
        .run(tauri::generate_context!());
    #[cfg(all(windows, feature = "diagnostic-startup-receipt"))]
    if let Err(error) = &startup {
        startup_receipt::builder_error(match error {
            tauri::Error::Runtime(_) => "builder-runtime",
            tauri::Error::PluginInitialization(..) => "builder-plugin",
            tauri::Error::CurrentDir(_) | tauri::Error::Io(_) => "builder-io",
            _ => "builder-other",
        });
    }
    startup.expect("why* shell failed to start");
}
