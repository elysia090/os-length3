# Forge Prompt

A Forge Prompt is a shell for one repository. The WHY core prepares its
[working directory, environment and explicit or default command](mod.rs).
[Ricebox](../../ricebox/prompt/README.md) owns the default shell argv;
[`shell/`](shell/shell.ts) starts it, on this machine or in the page, gives
it input and says once how it ended; [`copy/`](copy/) keeps the repository's
files the same in a shell of the page and in the store. The
[Forge session](../app/pages/bench/prompt/session.ts) shows what it says and
keeps the lines run in it.

| Entry | Where the shell runs |
| --- | --- |
| Native-capable Linux desktop | The desktop checks the selected root, then opens it through the native Prompt adapter. |
| Web, or a desktop without a native root | A Worker of the page boots the Linux guest that runs the shell. A Tauri window alone does not imply a native shell. |

The optional [Linux system console](../../ricebox/prompt/guest/README.md#open-the-same-system-console-from-why)
opens from **Runtime**, not Forge. It is a different entry, not a fallback.

## Check the right boundary

From the repository root, with Node dependencies installed and Rust's
`wasm32-wasip1` target available:

```sh
cargo test --locked -p ricebox --lib prompt_shell::tests
cargo build --locked --profile web -p why-core-web --target wasm32-wasip1
node --test why/prompt/shell/guest.test.ts
```

The Node test runs the page's side of the shell on the desktop's host; it does not launch a
desktop application. For the actual web entry, run `npm run selftest` with
a staged root ([selftest](../docs/operations.md#selftest)).

Native preparation (`.packages` and `.setup`) is unattended: standard
input is an empty stream, and the foreground shell or command still inherits
the caller's input. Preparation output remains visible.

On native Linux, Forge records one owner until exit. If the captured
`.packages` and `.setup` request nothing, the installed root is still present
under the storage lock, and there is enough space, this owner is ready from
the first write. Available space is an observation, not a reservation. An
unknown or low space reading, or any setup request (even a previously
prepared one), keeps the separate preparing and ready records.

For Linux **Busy** on reopen, stop the Forge Prompt from **Runtime** during
preparation, then reopen the same repository and rail position in the normal
Linux desktop. Close (×) and Escape hide the pane without stopping its shell.
The stopped launch must stay retired; type a fresh value in the new shell,
check its output, and observe its exit. Clearing a status flag or passing a
controller test does not establish that result.
The [stock Windows WebView2 test](../test/desktop/README.md) has its own
save, reopen and live-shell checks; a Linux or Chromium pass cannot replace it.
