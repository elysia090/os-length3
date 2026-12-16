# The first checked protected-mode kernel interval

This is the pinned Debian Installer 13.8 amd64 direct boot, not an ELF user
process, installed Debian system, or Prompt Worker. The checked interval
loads the first GDTR and stops before `MOV DS, AX`. Kernel initialization
is not complete and the machine has not entered long mode.

The source path follows the same compiler, verifier, and execution core:

1. `verifieder/boot/` admits the immutable bzImage, initrd, and command line
   to six nonoverlapping physical RAM ranges and checks the protected
   handoff. It constructs the setup header, E820, GDT, and five byte sources
   without allocating a flat 512 MiB buffer.
2. `compiler/x86/protected.rs` supplies initial protected-profile operands.
   CLD/CLI clear independently represented flag bits; privilege is checked
   for CLI. LEA uses the ordinary ModR/M/SIB decoder and the same affine
   address row, with a protected32 absolute-displacement and no REX context.
   Near CALL uses the common direct-control meaning with an explicit
   32-bit IP and stack operand width. Register POP uses the same
   checked read contract; when its destination is ESP, the loaded word
   wins. Ordinary 32-bit data loads/stores use the same sample lanes on
   this flat segment profile. A typed ADD/SUB status snapshot retains the
   latest arithmetic inputs until the owner publishes the final flags.
   Memory observations do not overwrite the saved quiet prefix before
   successful physical authorization. The protected32 decode also admits
   CPL0 LGDT/LIDT as a typed six-byte (limit16/base32) read, not as a GPR
   load. Its publication changes only the selected table register; it
   does not read the referenced table or reload a hidden segment cache.
   All eight register values project to low 32 bits at architectural cuts.
   The owner does not admit interrupt-enabled, tracing, paging, or virtual
   mode into this quiet slice, or guess at instructions split across pages.
3. `execution/protected/` fetches the funded prefix from the current owner,
   within one physical page, then calls the common compiler, Verifieder,
   checked Wasm-body evaluator and publication path. It publishes registers,
   EFLAGS, the exact decoded-byte EIP and retirements only after a checked cut.
   A funded CALL first checks the complete 4-byte SS-relative store; then the
   return word, stack pointer and control target become visible together.
   It does not fetch the target inside the same memory/control frontier.
   An ordinary data read or write also ends the checked interval. Failed
   authorization consumes only the attempted effect and publishes prior
   completed operations, never a partial load/store or register change. No old
   machine, guest replay, CPUID fabrication, or fallback path is linked.

The exact stock entrance is EIP `0x01000000`, ESI `0x9000`,
ESP `0x40000`, CS/DS `0x10/0x18`, CR0 `0x11`, and EFLAGS `0x2`.
A 0 grant makes no publication. Split grants retire CLD, CLI and
LEA ESP,[ESI+0x1e8] at end PCs `0x01000001`, `0x01000002` and
`0x01000008`. The next grant to CALL writes `0d 00 00 01` at ESP
`0x91e4` and retires to EIP `0x0100000d` with EFLAGS `0x2`.
A full 8192 grant retires the same four in one checked transfer. The
next grant reads that return word through POP EBP, then publishes
ESP `0x91e8`, EBP `0x0100000d`, and EIP `0x0100000e`. One more grant
covers SUB, LEA and the ordinary MOV store in one checked transfer:
EBP is `0x01000000`, EAX is `0x01b95010`, EFLAGS is `0x6`, and
the four bytes at `0x01b95012` are `10 50 b9 01`. All eight exact
single-instruction grants and the first three grouped cuts produce the
same state there. At `0x0100001a`, one more checked transfer reads
`2f 00 10 50 b9 01` and publishes GDTR base `0x01b95010`, limit
`0x2f`, with no cached segment change. A subsequent grant admits the
ordinary `MOV EAX, 0x18` and stops before `MOV DS, AX` (opcode `0x8e`)
at EIP `0x01000022`, ten retirements in total. The qualification
compares all ten single-instruction cuts against the five grouped cuts,
including the exact stack and descriptor-input bytes.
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

The Lean theorems check the zero-extended carrier and flag-lane
projection, and low-32 equality for sign-extended displacement and each
scaled index (1, 2, 4, 8). They also check that sampling the two store
columns preserves the architectural prefix, and the low-32 CALL
address and relative-target equations, the low-32 POP increment and
the loaded-ESP alias publication. The six-byte theorem checks the little-endian field split, not the
owner or x86 refinement. These theorems do not prove OpenPGP, physical
memory, x86 decoding, or the Linux machine as a whole.
The execution acceptance here is the stock-byte Rust retirement witness with
separate synthetic mode, privilege, memory-owner and page-boundary controls.
Hardware KVM and boot-to-shell remain unverified for this implementation.

Primary specifications: [Linux x86 direct boot](https://docs.kernel.org/arch/x86/boot.html#bit-boot-protocol);
[Intel SDM, CLD/CLI, POP, near CALL and LGDT/LIDT](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html).
