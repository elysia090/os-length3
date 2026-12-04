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

The first product slice does not mount a Ricebox workspace, configure OCI
nor migrate WHY/Tauri. It is the shared system-terminal admission, not
a claim about their default routes or end-to-end cold-start time.
