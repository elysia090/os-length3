# Run a Linux guest

[`runLinux(manifestURL, sha256, options)`](index.mjs) runs an authenticated
x86-64 release in Node or a browser Worker. Start at the [release
decoder](release.mjs), the [execution driver](execution/), then the [C
machine](machine/). The same CPU, MMU and devices serve both hosts. The
host supplies Wasm execution, scheduling and explicitly loaned I/O;
**guest Linux** supplies system calls, processes and filesystems. There is
no host-Linux or TSLinux fallback in this entry.

## Bidirectional serial terminal

This is the shortest end-to-end check of an **unmodified Debian kernel
and shell running a new command**. It boots an initramfs with a test PID 1,
not a whole Debian installation. From the repository root, set these
variables to local inputs:

| Variable | Required input |
| --- | --- |
| `KERNEL` | Debian installer bzImage `6.12.117+deb13-amd64`; SHA-256 `14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed` |
| `ROOTFS` | Debian 13.7 amd64 root tar.gz from the [pinned root list](../../../why/prompt/roots/pins.rs); [staging](test/stage-debian.py) verifies the archive and each of the four files used: dash, ld-linux, libc and debian_version. |
| `WASI_CLANG` | Absolute path to clang from WASI SDK 34.0 Linux x86-64; SDK archive SHA-256 `b761e3a0721dbae9c09a0059e5fdb2bf917d1b4a8a7b430fb3b5aafb0984b2c4`. |
| `HISTORY` | Clean [checkout at c701498](https://github.com/elysia090/os-length3/tree/c701498d69e49bb67b490b8c8fe2d2eef00d0718) with its Zydis and Zycore submodules. The [rebuild script](test/rebuild-archive.sh) checks all three revisions and both output digests. |
| `AMD64_CC` | C compiler that can build a static Linux amd64 test PID 1. |

Use Python 3.11 or later and a fresh output path with no spaces, quotes or
backslashes. Build the current machine and the pinned instruction emitter;
only `compiler.object` from the historical pair goes into this guest:

```sh
set -eu
system=ricebox/sods/system
out=$(mktemp -d)
make -C "$system/machine/vm" check wasm WASM_CC="$WASI_CLANG"
vm="$system/machine/vm/build/vm.wasm"
sh "$system/test/rebuild-archive.sh" "$HISTORY" "$WASI_CLANG" "$out/modules"
emitter="$out/modules/compiler.object"
pin=$(python3 "$system/test/stage-debian.py" "$KERNEL" "$ROOTFS" "$vm" \
  "$emitter" "$out/tty" --tty --amd64-cc "$AMD64_CC")
node "$system/test/replay.mjs" "$out/tty" "--stock-tty=$pin"
```

For Node **and** Chromium, insert the path to the Chromium executable after
`"$out/tty"` in the last command. The [witness](test/witness.mjs) waits for
Debian's foreground `dash -i` prompt on `/dev/ttyS0` before choosing a fresh
command challenge. It checks the command output (not just an echo) and shell exit status 37.
A wrong manifest pin, missing kernel or corrupt kernel extent must be
rejected before the engine loads. A kernel log alone does not pass.

For noninteractive execution, use a fresh staging directory, omit `--tty`
and replay with `--stock-userspace=PIN` using the new manifest digest. PID 1
mounts `/proc`, verifies a real host-only file is *absent* from the guest,
and observes the stock Debian shell printing `RICEBOX-DEBIAN-SHELL 13.7`
and exiting 37. Neither gate verifies a desktop terminal, Prompt/Muk
integration, booting systemd, or a particular latency.

## Durable workspace through a Linux block device

The [optional disk lease](index.d.mts) lends a fixed sector-aligned volume,
not a host path. The C machine admits the DMA request; the host performs it
and reports the matching completion. Guest Linux owns ext4 and `fsync`.
A failed backing flush must reach the guest as an I/O error. The lease is
exclusive until outstanding operations finish and the volume closes; a new
supervisor uses a fresh generation. With no loan there is no block device.

Set `MODULE_DIR` to the seven raw `.ko` files named and hashed in the
[volume fixture](test/volume/stage.py). Use the Debian 6.12.117-1 amd64
installer modules (decompress any `.ko.xz` without modifying the contents).
With the tools and variables above and `mke2fs` with ext4 metadata checksums:

```sh
node "$system/test/volume/contract.mjs" "$KERNEL" "$vm"
python3 "$system/test/volume/stage.py" "$KERNEL" "$vm" "$emitter" \
  "$MODULE_DIR" "$out/volume" --amd64-cc "$AMD64_CC" \
  --vm-pin 234cec7f70edeb73cd68e3233e1ea05bec0890e47736b2951f606998b0fd3be0
node "$system/test/volume/replay.mjs" "$out/volume" /path/to/chromium
node "$system/test/volume/replay.mjs" "$out/volume" --fail-flush-only
```

Two fresh Node processes or dedicated Chromium Workers boot the same disk.
The first mounts ext4, writes random bytes and fsyncs the file and directory;
the second must recover those bytes. The negative run fails the backing
flush and requires the guest to observe EIO. This verifies teardown and
reopen, not power-loss durability.

COM1 is the console; its [input callback](index.d.mts) peeks before the C
UART accepts a byte. An optional, separate COM2 lease carries a byte stream
for callers such as [Prompt](../../prompt/guest/). Sods does not recognize
shell prompts or interpret that protocol.

## Archived boot witnesses

These are narrower regression checks, not substitutes for the shell test:

- **Stock decompressor relocation.** With the pinned modules built above,
  run `pin=$(node "$system/test/stage-stock.mjs" "$KERNEL" "$out/modules" "$out/reloc")`
  then `node "$system/test/replay.mjs" "$out/reloc" "--stock-relocation=$pin"`.
  The decompressor's `KASLR disabled` message proves relocation; this empty
  initramfs does not establish kernel startup or userspace execution.
- **Archived release.** Extract `artifact/release` from the [0.1.0 Web
  archive](https://github.com/elysia090/os-length3/tree/c701498d69e49bb67b490b8c8fe2d2eef00d0718/artifact/web)
  and run `node "$system/test/replay.mjs" /path/to/artifact/release`.
  The witness pins the archive's own manifest and requires Linux 7.2.7's
  attempt to start `/init`. It does not establish a running PID 1.
