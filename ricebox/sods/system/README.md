# Sods system execution

The executable entry is `runLinux` in `linux.mjs`. It accepts one
authenticated amd64 Linux release and runs it on the historical Sods C
CPU/MMU/device implementation and its C-to-Wasm instruction emitter. Both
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
