# Stock translated Prompt on Windows

Use a disposable Windows x64 session with the WebView2 Runtime and an English UI. From a checkout with `npm ci` and Node 22, use the normal **Desktop (x86_64-pc-windows-msvc)** CI build and its sibling `why.exe`. Do not set an indexed root or replace the Remote: the stock archive Worker fetches its normal distribution from `https://os.length3.com/webroot/`.

```powershell
node why/test/desktop/webview2.ts target/release/why-desktop.exe
```

The test creates a fresh native data directory. It saves a new repo from Forge, checks the actual file, closes the process, and reopens the repo in a new process with **another empty WebView2 profile**. A real interactive Bash must print its version and the saved bytes, receive a second edit while retaining its session variable, then exit with code 37. The test only attaches to the loopback debugger endpoint created inside its own temporary profile ([WebView2 debugger discovery](https://learn.microsoft.com/en-us/microsoft-edge/web-platform/devtools-mcp-server), [Playwright attachment](https://playwright.dev/docs/webview2)); it does not mock IPC, Workers, files or the Remote.

On an elevated CI runner, [WebView2 ignores the environment overrides](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/security#for-an-elevated-host-app-use-appropriate-override-flags). The test copies the two unchanged binaries into its scratch directory and launches each window with a medium-integrity, non-administrator token on the same account and desktop. No machine settings, directory permissions, runtime versions, or build inputs are changed.

The last line gives the receipt directory. It includes executable hashes, runner and application integrity labels, installed and connected WebView2 versions, Worker URL, guest transcript and pass/fail; a failed UI check also attempts a screenshot. A build, a Chrome run or an adapter test is not a pass. This qualifies the current desktop route only, not an indexed desktop cutover.

If the stock process exits abnormally, the Windows CI job reads Application Error event 1000 for that exact process, staged executable, and launch window. The receipt records the faulting module and offset when Windows reported them. This is read-only diagnosis; it does not change the runtime configuration or turn a failure into a pass.
