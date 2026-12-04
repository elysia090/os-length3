# Sods system execution

The public execution entry is `runLinux` in `index.mjs`. The transport-free
release decoder is `release.mjs`; fetching and machine execution stay private.
The executable accepts one
authenticated amd64 Linux release and runs it on the Sods C CPU/MMU/device
implementation and its C-to-Wasm instruction emitter. Both
Node and the browser Worker run the same code and do not provide Linux
syscalls to the guest. Sods does not choose a distribution, install an OCI
runner, or own a terminal client.

This first cut deliberately does not switch the shipped Prompt entry or
claim a completed replacement. The host-native Muk and synthetic Linux
entries are still shipped; they are not fallbacks in this entry. Retiring
them requires real same-hash Muk-in-Linux and Prompt parity, including
terminal lifecycle and durable workspace. A kernel printk before exec is
not a user-authored PID 1 witness or a shell acceptance result.

## Reproduce the boot boundary

Extract `artifact/release` from the existing 0.1.0 Web archive in
[`c701498d69e49bb67b490b8c8fe2d2eef00d0718`](https://github.com/elysia090/os-length3/tree/c701498d69e49bb67b490b8c8fe2d2eef00d0718/artifact/web).
The test pins the SHA-256 of that archive's *own* manifest
(`7ae8a85018b49656c8212e4984baf9500656ee3a2ef642a149752954924729f9`).
Do not mix it with the separate `browser-boot-closure-1011` manifest.
No binaries, distro files, or generated outputs are added here.

```sh
node ricebox/sods/system/test/replay.mjs /path/to/extracted/artifact/release /path/to/chromium
```

Without the second argument the same entry runs in Node only. An isolated
test container with no Chrome sandbox support can explicitly authorize
`--chrome-no-sandbox` for this loopback-only fixture. First the test
rejects a mismatched manifest, a missing kernel and a corrupt kernel
extent before engine bytes load. Then Linux 7.2.7's console must report
both boot and the kernel's attempt to start `/init`. Delivery and trust
do not depend on the current host or on a compiled userspace artifact.

The implementation under `execution/` is the executable module closure
from that archive (`90ea11b…` in its provenance), not a new emulator and
not the modules named in the existing Sods userspace kernel. The
following build reconstructs both C modules bit-for-bit; it does not
substitute a newer compiler against the archived pin.


## Reproduce the stock Debian continuation regression

The fixture uses Debian's unchanged amd64 installer bzImage
`6.12.117+deb13-amd64` (SHA-256 `14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed`).
Verify the file against the exact digest; the Debian mirror's `current`
alias can move. This is an initramfs-only machine, not a bootable Debian
installation: the tiny newc archive contains only its trailer.

With the historical checkout's pinned Zydis and Zycore initialized, use
the official WASI SDK 34.0 Linux x86-64 clang. Its archive SHA-256 is
`b761e3a0721dbae9c09a0059e5fdb2bf917d1b4a8a7b430fb3b5aafb0984b2c4`.

```sh
sh ricebox/sods/system/test/rebuild-archive.sh OLD_CHECKOUT /path/to/sdk/bin/clang FRESH_MODULES
pin=$(node ricebox/sods/system/test/stage-stock.mjs DEBIAN_BZIMAGE FRESH_MODULES FRESH_RELEASE)
node ricebox/sods/system/test/replay.mjs FRESH_RELEASE /path/to/chromium --stock-relocation="$pin"
```

The decompressor's own `KASLR disabled: 'nokaslr' on cmdline.` line is a
witness after it relocates its compressed image, not a kernel boot or
shell witness. At the previous failure, RIP `0x10002aa` was `REP MOVSQ`.
RCX decreased from 1,519,104 to 469,760; the difference is exactly 4,099
256-element quanta. Page supplies and committed quanta exhausted one
common host counter. The C emitter's quantum result has already
committed the bounded chunk and retains the continuation. It now resets
the host retry budget instead of consuming it. This keeps the
no-progress budget, cancel and task-yield points; it does not change
guest code, virtual time, or any instruction's retirement.

## Reproduce unmodified Debian through a real shell command

The VM source now builds from [machine/](machine/), without restoring an
older app, kernel, or runtime path. The new direct-boot profile has no PCI,
Super-I/O or i8042 device, but its explicit probe ports provide the same
width-correct unconnected-bus law. All unrelated I/O still refuses. Debian's
stock binary is not patched; the guest dependencies are unchanged files from
the pinned Debian 13.7 amd64 root archive used in WHY. The test stages only
dash, ld-linux-x86-64.so.2, libc.so.6, the Debian version file and a tiny C
PID 1, never a distro download at runtime.

Rebuild the paired emitter as above, build the current machine, then stage
a fresh fixture. Use a native amd64 C toolchain (or pass a Linux amd64
cross-compiler via --amd64-cc) and Python 3.11 or later. The emulator
binary, stock kernel, root archive and extracted file pins are verified
independently.

    make -C ricebox/sods/system/machine/vm check wasm WASM_CC=/path/to/sdk/bin/clang
    pin=$(python3 ricebox/sods/system/test/stage-debian.py DEBIAN_BZIMAGE DEBIAN_ROOTFS \
      ricebox/sods/system/machine/vm/build/vm.wasm FRESH_MODULES/compiler.object FRESH_DEBIAN)
    test -s FRESH_DEBIAN/host-witness-not-lent
    node ricebox/sods/system/test/replay.mjs FRESH_DEBIAN /path/to/chromium --stock-userspace="$pin"

Both transports exercise the same Sods execution entry. PID 1 must read
Linux's version, mount /proc, and observe ENOENT for the real host-only
file that was not loaned. It launches Debian's own dynamic dash, which must
print RICEBOX-DEBIAN-SHELL 13.7. Only an observed exit status of 37 produces
the final RICEBOX-DEBIAN-EXIT 37. Bad manifest, missing and corrupt kernel
extents are rejected before loading VM code.

This is a cold, noninteractive userspace witness for the pinned Debian
profile, with a serial console and initramfs. It is not a whole-disk,
Prompt/Muk integration, interactive TTY or performance acceptance test.

## Bidirectional serial terminal

The same entry can borrow a caller-owned byte queue. Its readConsoleByte
callback peeks on false and consumes only after a true notification from
the C UART owner; null or undefined means no pending byte. Sods does not
read a host terminal, choose shell arguments, or recognize prompts.

To reproduce the interactive test, stage the same inputs with
stage-debian.py --tty, then select --stock-tty=PIN in replay.mjs. The
fixture starts Debian's real dash -i as the foreground controlling
process of /dev/ttyS0. The test waits for the actual prompt and only
then creates an unpredictable command challenge. Both hosts must
consume every transmitted byte, print the challenge response, and
return the observed shell exit status of 37. This does not test
terminal UI, resize, signal forwarding or durable workspace.

## Durable workspace through a Linux block device

The optional disk argument is an exclusive physical-volume lease, not a
filesystem path or a guest syscall handler. It consists of an identity (four
unsigned 64-bit BigInts), a fresh supervisor generation (a nonzero unsigned
64-bit BigInt), and a volume with a fixed sector-aligned byte extent and
read(offset, bytes), write(offset, bytes), flush(), and close(). The owner must
keep the extent and lease stable until close. Read returns exactly the requested
bytes; writes and flushes resolve only on successful completion. An outstanding
operation finishes before ownership can be released, including on cancellation.

The C machine alone admits the request and chooses its DMA ranges; the host
performs that one operation and returns its ticket. Linux owns partitioning,
filesystems, journaling and the meaning of fsync. A failed or short host
operation is a Linux block I/O error. Without a lease there is no block MMIO
page or ACPI device. The concrete profile has one virtio-mmio block device at
0x38000000 and legacy IRQ 11; there is no network or generic PCI fallback.

The conformance fixture uses the same unchanged Debian bzImage and an amd64
C toolchain for a small test PID 1 (not a production init). Supply the named raw modules from the Debian 6.12.117-1
amd64 installer udebs: ext4-modules for crc16/jbd2/mbcache/ext4,
crypto-modules for crc32c_generic, plus that release's virtio_mmio and
virtio_blk. Uncompress the .ko.xz files with xz -dc, without rewriting or
stripping the module. All seven raw SHA-256 digests are checked. Use
mke2fs with its default ext4 metadata checksums enabled.

    system=ricebox/sods/system
    make -C "$system/machine/vm" check wasm WASM_CC=/path/to/sdk/bin/clang
    vm="$system/machine/vm/build/vm.wasm"
    node "$system/test/volume/contract.mjs" DEBIAN_BZIMAGE "$vm"
    python3 "$system/test/volume/stage.py" DEBIAN_BZIMAGE "$vm" \
      FRESH_MODULES/compiler.object EXACT_DEBIAN_MODULE_DIR FRESH_VOLUME \
      --vm-pin 234cec7f70edeb73cd68e3233e1ea05bec0890e47736b2951f606998b0fd3be0
    node "$system/test/volume/replay.mjs" FRESH_VOLUME /path/to/chromium
    node "$system/test/volume/replay.mjs" FRESH_VOLUME --fail-flush-only

Node runs each boot in a fresh process with separate open/close lifetimes.
Chromium runs each boot in a fresh dedicated Worker with separate OPFS sync
access handles; the seed is copied only once. Guest Linux actually mounts ext4
and fsyncs the data and containing directory; the test requires successful
guest-originated host flushes. The second kernel must mount the existing
image and read the exact random bytes written by the first. The guarantee here
is process/Worker teardown and reopen, not a browser process restart,
crash or power-loss guarantee. The negative run uses a separate fresh file
and fails backing flushes only after Linux mounted it: the guest must observe
EIO from its durability request and not print success. No Prompt/Muk
integration is implied.

An explicit controlPort lends a second independent byte source and sink
on COM2/IRQ 3. Without the loan COM2 still floats high without mutating
state. Each direction preserves line identity and its admitted ticket.
No output parser is in Sods. The [guest-owned Prompt protocol](../../prompt/guest/)
is one consumer; it does not alter Linux's control of COM1 or the disk.
