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
not the modules named in the existing Sods userspace kernel. Compiler
reconstruction from source and moving the supported startup to this
entry are separate gates; this cut does not substitute a newer compiler
against the archived pin.
