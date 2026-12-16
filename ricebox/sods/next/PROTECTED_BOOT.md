# The first checked protected-mode kernel interval

This is the pinned Debian Installer 13.8 amd64 direct boot, not an ELF user
process, installed Debian system, or Prompt Worker. The checked interval
ends before the first `LEA`; kernel initialization is not complete.

The source path follows the same compiler, verifier, and execution core:

1. `verifieder/boot/` admits the immutable bzImage, initrd, and command line
   to six nonoverlapping physical RAM ranges and checks the protected
   handoff. It constructs the setup header, E820, GDT, and five byte sources
   without allocating a flat 512 MiB buffer.
2. `compiler/x86/protected.rs` supplies the initial protected-profile
   flag effects. On a flat, nonvirtualized CPL0 entry, CLD clears DF and
   CLI clears IF only if CPL is at most IOPL. The owner never admits
   interrupt-enabled, tracing, paging, or virtual mode into this quiet slice.
3. `execution/protected/` fetches the funded prefix from the current owner,
   within one physical page, then calls the common compiler, Verifieder,
   checked Wasm-body evaluator and publication path. It updates EFLAGS,
   EIP and retirement together only after a full checked cut. No old
   machine, guest replay, CPUID fabrication, or fallback path is linked.

The exact stock entrance is EIP `0x01000000`, ESI `0x9000`,
ESP `0x40000`, CS/DS `0x10/0x18`, CR0 `0x11`, and EFLAGS `0x2`.
A 0 grant makes no publication. Split grants retire CLD then CLI and
publish `0x01000001`, then `0x01000002`. A full 8192 grant retires the
same two in one checked transfer and stops before opcode `0x8d`.
No subsequent instruction is attempted via a different evaluator.

## Replay

Use the original signed 13.8 installer tuple and its
[WIP37 immutable manifest and authentication steps](https://github.com/elysia090/os-length3/blob/19704dfdc19f414476c1a7536b19df43d053082b/ricebox/sods/test/machine/debian/README.md).
The [Debian snapshot](https://snapshot.debian.org/archive/debian/20261123T000000Z/dists/trixie/)
resolves that time to `20261122T203011Z`. Qualification verified all
seven file lengths and SHA-256, the three pinned public-key signatures
over InRelease, the signed checksum-list link to both boot files, and the
original init/debug helper members of the initrd without unpacking it.
No input, key, or log is bundled here. The example rechecks exact lengths
and SHA-256 before handing bytes to the existing runtime API; it does not
replace the independent archive signature check.

```sh
cargo test --release --locked --offline --all-targets
cargo build --release --locked --offline --lib --target wasm32-unknown-unknown
lean -DwarningAsError=true proof/ProtectedFlags.lean
cargo run --release --locked --offline --example stock_boot -- "$DEBIAN_INPUTS"
```

The Lean theorems check the exact 32-bit/64-bit carrier relation, composition,
and preservation of every bit other than DF and IF. They do not prove OpenPGP,
physical memory, x86 decoding, GDT loading, or the Linux machine as a whole.
The execution acceptance here is the stock-byte Rust retirement witness with
separate synthetic mode, privilege, memory-owner and page-boundary controls.
Hardware KVM and boot-to-shell remain unverified for this implementation.

Primary specifications: [Linux x86 direct boot](https://docs.kernel.org/arch/x86/boot.html#bit-boot-protocol);
[Intel SDM, CLD/CLI](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html).
