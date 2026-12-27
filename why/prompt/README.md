# Forge Prompt

A Forge Prompt is a shell for one repository. The WHY core prepares its
[working directory, environment and explicit or default command](mod.rs).
[Ricebox](../../ricebox/prompt/README.md) owns the default shell argv;
[the Forge session](../app/pages/bench/terminal.ts) owns the launch,
its input and output, and its retirement.

| Entry | Where the shell runs |
| --- | --- |
| Native-capable Linux desktop | The desktop checks the selected root, then opens it through the native Prompt adapter. |
| Default web or translated desktop | The archive Worker runs the shell. A Tauri window alone does not imply a native shell. |
| Explicit indexed web build | The published Worker receives the captured repo view. It cannot start the guest until the owning core confirms the revision and the page grants one permit. A rejected view does not retry through the archive. |

The optional [Linux system console](../../ricebox/prompt/guest/README.md#open-the-same-system-console-from-why)
opens from **Runtime**, not Forge. It is a different entry, not a fallback.

## Check the right boundary

From the repository root, with Node dependencies installed and Rust's
`wasm32-wasip1` target available:

```sh
cargo test --locked -p ricebox --lib prompt_shell::tests
cargo build --locked --profile web -p why-core-web --target wasm32-wasip1
node --test why/app/pages/bench/terminal-admission.test.ts why/app/pages/bench/translated-tauri.test.ts
```

The Node tests exercise the indexed admission fence and desktop route
selection; neither launches a desktop application. For the actual web
entry, run the [indexed Chromium test](../docs/operations.md#selftest) with
a staged root and its trusted hash.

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
