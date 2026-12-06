# Stock translated Prompt on Windows

Use a disposable Windows x64 session with the WebView2 Runtime and an English UI. From a checkout with `npm ci` and Node 22, use the normal **Desktop (x86_64-pc-windows-msvc)** CI build and its sibling `why.exe`. Do not set an indexed root or replace the Remote: the stock archive Worker fetches its normal distribution from `https://os.length3.com/webroot/`.

```powershell
node why/test/desktop/webview2.ts target/release/why-desktop.exe
```

The test creates a fresh native data directory. It saves a new repo from Forge, checks the actual file, closes the process, and reopens the repo in a new process with **another empty WebView2 profile**. A real interactive Bash must print its version and the saved bytes, receive a second edit while retaining its session variable, then exit with code 37. The test only attaches to the loopback debugger endpoint created inside its own temporary profile ([WebView2 debugger discovery](https://learn.microsoft.com/en-us/microsoft-edge/web-platform/devtools-mcp-server), [Playwright attachment](https://playwright.dev/docs/webview2)); it does not mock IPC, Workers, files or the Remote.

The last line gives the receipt directory. It includes executable hashes, WebView2 user agent, Worker URL, guest transcript and pass/fail; a failed UI check also attempts a screenshot. A build, a Chrome run or an adapter test is not a pass. This qualifies the current desktop route only, not an indexed desktop cutover.
