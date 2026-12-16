# Static ELF entry and initial process words

The address authority is the actual ELF file, not the candidate or a copied
instruction example. `compiler::elf::Image::parse_at` takes ownership of the
file and, for a static PIE, requires an explicit page-aligned bias. The image
records file-backed logical PT_LOAD ranges and a unique readable PHDR address.
`Image::entry_code` borrows one executable slice; `verifieder::elf::verify_entry`
selects that same slice independently of the candidate before invoking the
canonical verifier.

ET_EXEC is accepted at bias zero. This static PIE profile admits no PT_INTERP,
DT_NEEDED, text relocations, external-symbol/IRELATIVE relocations or enabling
GNU architecture properties. Only RELA records on the validated file table
with R_X86_64_RELATIVE and fully writable, non-executable targets are admitted.
It does not install or apply these records. The snapshot is pre-relocation:
a no-interpreter static PIE may run its own relocation code. Other ELF metadata
and dynamic initializers are not interpreted. Timing and general ELF validity
are not claimed.

`execution::initial_stack::prepare` builds the static-process stack words and
initialized byte suffix: argc, argv, envp, the declared auxiliary-vector
subset, alignment, strings, AT_EXECFN and 16 caller-supplied bytes for
AT_RANDOM. It rejects a missing/ambiguous PHDR mapping, an overlapping or
unaligned reservation, malformed strings and insufficient space. It returns a
deterministic RIP/RSP state for the same verified driver, not Linux ptrace
state. No pages are mapped and no host effects occur here.

The pinned Bash fixture (SHA-256
`b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f`)
has 4 PT_LOADs and 3,518 checked RELATIVE records; no record is applied. At
bias `0x400000`, entry is `0x41695f`; PHDR is `0x400040`, with 11
headers of 56 bytes. Its real 3-byte entry XOR was compiled, independently
verified and retired through the prepared state (RIP `0x416962`, RBP zero,
RSP unchanged). This is actual entry execution, not a Bash command run.

```sh
SODS_BASH_ELF=/path/to/pinned/bash RUSTFLAGS=-Dwarnings \
  cargo test --offline --locked --test elf --test initial_stack -- --include-ignored
RUSTFLAGS=-Dwarnings cargo build --offline --locked --release --target wasm32-unknown-unknown
```

The independently assembled native ELF oracle reads its own kernel-supplied
stack. Eleven normalized fields match: argc, initial characters of two args
and the environment, RSP alignment, PHDR, PHENT, PHNUM, page size, BASE and
ENTRY. Native exits 37. This is an ABI witness, not equivalence of every
Linux auxv field, stack memory contents below RSP, RELA self-relocation, VM
mapping, dynamic loading, Linux syscalls or whole-Bash execution.
