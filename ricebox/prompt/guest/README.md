# Prompt in a real guest Linux

The system Starter opens the same published Worker URL as the indexed
Starter, but its staged site contains one Sods-only owner. This is an
explicit linux-system-v1 capsule, not an alternate loader on error. The
page's pin names the release; the Worker authenticates boot materials
before use and cannot choose another release, the synthetic kernel, or a
host shell. This does not switch the default distribution or admit Muk.

A stock Linux 8250 driver owns two independent UARTs. COM1 (IRQ 4) is a
controlling terminal, with the kernel's line discipline and ordinary byte
input and output. COM2 (IRQ 3) is lent only for the Prompt control session.
PID 1 retains the controlling session while the shell runs in its own
foreground group. Linux sees two byte devices; Sods never infers a prompt, command, or exit
from terminal bytes. This PID 1 protects the control descriptor and runs
the terminal command as guest uid/gid 1000. The capsule supplies its
command at exactly one explicit --prompt-argv boundary; incidental Linux
startup options cannot become argv. The terminal gets no control
descriptor. Terminal suspend/interrupt bytes stay bytes, rather than a
page-side emulation of Linux signals.

The control stream has one frame shape: ASCII PRM1, one type byte, a
reserved zero byte, a little-endian 16-bit status, and a 16-byte session
value. PID 1 sends a zero-session HELLO after configuring COM2. The host
then lends a fresh 16-byte nonce and little-endian columns and rows (two
bytes each). With that nonce, READY follows the actual child exec; EXIT
reports the raw wait status after draining the TTY. FAULT carries an errno.
Missing, reordered, unrelated-session, invalid or partial frames do not
open another route or publish a fabricated exit. The page's asset
deadline remains 30 seconds; only the authenticated system boot enters a
separate wait for READY. Terminal output is bounded by explicit consumer
acknowledgements.

## Reproduce the actual Starter entry

Use the unchanged Debian bzImage and root archive described in
[Sods system verification](../../sods/system/README.md) and the paired
emitter. Build the current machine and supply its freshly recorded hash.

    system=ricebox/sods/system
    make -C "$system/machine/vm" check wasm WASM_CC=/path/to/sdk/bin/clang
    vm="$system/machine/vm/build/vm.wasm"
    vm_pin=$(sha256sum "$vm" | cut -d ' ' -f 1)
    pin=$(python3 ricebox/distribution/verification/stage-system-prompt.py \
      DEBIAN_BZIMAGE DEBIAN_ROOTFS "$vm" FRESH_MODULES/compiler.object "$PWD/CAPSULE" \
      --vm-pin "$vm_pin")
    printf '{"guest":{"profile":"linux-system-v1","directory":"./CAPSULE","releaseSha256":"%s"},"terminal":{"cols":83,"rows":29}}\n' \
      "$pin" > system-prompt.json
    node ricebox/distribution/build/npm.ts NEW_PACKAGE --runtime-only
    node NEW_PACKAGE/ricebox/distribution/starter/stage.js system-prompt.json NEW_SITE
    RICEBOX_SYSTEM_STARTER_SITE=NEW_SITE RICEBOX_STARTER_CHROME=/path/to/chromium \
      node --test ricebox/distribution/verification/test/starter-system.integration.ts

Only use RICEBOX_STARTER_CHROME_NO_SANDBOX=1 in an isolated test container
without Chromium sandbox support. The witness uses the actual browser
page, trusted DOM input, the existing Worker route, the released Sods
loader and the unchanged kernel. It checks exact wait status and uses a
nonce selected after READY. It also substitutes old/corrupt assets and
cancels a held boot; there is no secondary asset request on failure.

This admission does not configure OCI or migrate the default WHY/Tauri
routes. The fixture is an executable behavior check, not a cold-start target.

## Open the same system console from WHY

An explicitly built web preview adds **Runtime → Environments → Open Linux
console**. The preview uses the same Sods Worker bundle, input readiness,
exit protocol and VT attachment as the Starter. It does not expose the
guest to Files or lend repositories, dotfiles, keys, clipboard, host paths
or OCI options. Forge launch is unavailable in this preview; it never falls
back to the indexed/archive Worker. The ordinary WHY build and native hosts
do not select this profile.

Build the diskless `CAPSULE` above; choose the explicit web build and a fresh
output directory:

    WHY_SYSTEM_CAPSULE="$PWD/CAPSULE" WHY_SYSTEM_CAPSULE_SHA256="$pin" \
      VITE_LENGTH3_REMOTE='' node node_modules/vite/bin/vite.js build \
      --config why/app/vite.config.ts --outDir "$PWD/WHY_SYSTEM_PREVIEW"
    WHY_SYSTEM_CONSOLE_SITE="$PWD/WHY_SYSTEM_PREVIEW" \
      RICEBOX_STARTER_CHROME=/path/to/chromium \
      node --test why/test/app/system-console.integration.ts

Do not set the indexed build variables together with the system variables.
The probe opens the actual WHY page and checks one rejected capsule and one
complete cold guest boot, with no input before the control READY and an exact
response to a nonce typed through the console.

## Lend one selected workspace

An embedding can stage an explicit workspace-required capsule with
`guest.workspace = "required"`. No workspace is assumed from the page origin,
and this staged page never auto-starts. The embedding imports
`startWithWorkspace(file)` from the page's existing
`ricebox-js/distribution/starter/shell.js` module and supplies its already
selected `FileSystemFileHandle` that supports a writable sync access handle.
A path, a name, an ambient OPFS search or a second mount source is not an
alternative grant.

The single published Worker authenticates the release/initial executable
material before asking for the file. That request carries a fresh one-use
challenge. An unsolicited or stale response cannot open the file or start the
guest. The Worker waits for the exclusive handle; Sods lends the bounded
extent as a block device and owns the I/O boundary. Linux mounts its actual
device on `/work` and starts the shell there. A normal shell exit unmounts it
before Prompt reports the wait status. An explicit Worker retirement is not
a substitute for an application durability acknowledgement. The capsule opts into that policy
via `--prompt-workspace` before the existing argv boundary; where necessary
its authenticated initramfs also contains its own kernel modules, explicitly
named with `--prompt-module=/guest/file.ko`. No host pathname enters Linux.

For the Debian browser fixture above, append `--workspace-modules MODS` to
`stage-system-prompt.py` using the exact package modules described in
[Sods block volume verification](../../sods/system/README.md#durable-workspace-through-a-linux-block-device).
Set `"workspace":"required"` in the author’s guest object to stage that capsule.
Prepare a disposable ext4 file whose root contains `workspace-proof` with a
single line of 16 lowercase hexadecimal digits. Set
`RICEBOX_SYSTEM_STARTER_WORKSPACE_SEED` to that file and
`RICEBOX_SYSTEM_STARTER_WORKSPACE_VALUE` to that line for the same Chrome test.
Its external test owner seeds one OPFS file and lends its handle through the
production entry. It probes a wrong launch challenge before asking the real
shell to read the granted workspace. This is not a claim about a
previously-acknowledged write surviving physical power loss.

### Verify abrupt recovery through the Starter

Build the same Debian workspace fixture with `--workspace-durability`
as well as `--workspace-modules MODS`. The extra executable is test-only.
Use a disposable, initially empty ext4 image with a root writable by the
guest user (UID and GID 1000):

    truncate -s 16M EMPTY_EXT4
    mke2fs -q -F -t ext4 -b 4096 \
      -E root_owner=1000:1000,lazy_itable_init=0,lazy_journal_init=0 EMPTY_EXT4

Point `RICEBOX_SYSTEM_STARTER_WORKSPACE_SEED` at that image in the same
browser test. Run once with `RICEBOX_SYSTEM_STARTER_DURABILITY=abrupt` and
once with `RICEBOX_SYSTEM_STARTER_DURABILITY=held-error`. The former runs two
cold boots. A separate fresh grant for the same active file must fail at
its exclusive native open without booting a second Linux. In the live,
already attached Worker the test holds the next
physical OPFS flush without blocking its event loop. The Linux command
must not report successful `fsync` while that call is held. On success the
native flush really returns, the command acknowledges the file and
directory, and the page abruptly terminates the still-active Worker, with
no guest unmount or application-level handle close. The next independent
grant reopens the same OPFS file without reseeding and checks the exact
native guest file bytes. The failure case rejects the held operation
before the native flush and requires `EIO` from the actual file fsync,
without a durability acknowledgement. The timing is a controlled test
delay, not a performance measure. This does not model loss of power.
