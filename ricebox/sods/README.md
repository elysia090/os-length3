# Sods: instructions and the machine

Sods owns x86-64 instruction translation, the compiled formats, and the host
execution boundary. [TSLinux](../tslinux) owns the kernel-less implementation
of Linux services. [The independent system entry](system/) runs guest Linux
under its own execution contract; it does not depend on TSLinux. Ricebox owns
distribution and which mode a launch uses. Muk owns OCI setup.

## Translator entries

| Source | What it gives |
| --- | --- |
| `runtime/translate.ts` | Load the translator, prepare an executable artifact, and encode/decode its cached form |
| `runtime/host.ts` | Host clocks, random bytes, shared memory, Worker facilities, and artifact byte/digest facilities |
| `runtime/targets.ts` | The supported translation and host target table |

Build the native translator and the Wasm frontend from the repository root:

```sh
cargo build --locked --release --manifest-path ricebox/sods/Cargo.toml
cargo build --locked --release --target wasm32-unknown-unknown --lib --manifest-path ricebox/sods/Cargo.toml
cargo test --locked --release --manifest-path ricebox/sods/Cargo.toml
```

`ricebox/sods/target/release/sods [--whole] IN.elf OUT.wasm` translates an
ELF file; it does not run it. `node ricebox/sods/package/npm.ts NEW_DIRECTORY`
builds a private tarball source with the explicit `sods/translate`, `sods/host`
and `sods/targets` exports. It contains no TSLinux or Ricebox services.
For the relocated Node execution runner and Worker checks, see [TSLinux](../tslinux).

## What runs where

`runtime/targets.ts` is the table (`node ricebox/sods/runtime/targets.ts` prints it; a test holds this copy to it).
A state is one of four, never read as another: **verified** (a check of this repository runs it there),
**unverified** (what is made should run there; no check does), **unimplemented** (owed: what it needs is named),
**excluded** (cannot be on that platform: the reason is named, and it is not owed). The order things are made in is
not the goal made smaller: all nine pairs of instruction sets are the goal.

| Input | Runs on | Where | State |
| --- | --- | --- | --- |
| x86-64 | x86-64 | linux | verified: `ricebox/tslinux/test/programs/run.sh` |
| x86-64 | x86-64 | macos | unverified: the same WebAssembly under node there (host.ts asks node, not the system); no check runs on macos |
| x86-64 | x86-64 | windows | unverified: the same WebAssembly under node there (host.ts asks node, not the system); no check runs on windows |
| x86-64 | x86-64 | browser, worker | verified: `why/test/app/linux.spec.ts` |
| x86-64 | x86-64 | bare | unimplemented: a host with no system under it: host.ts answers for a page, a Worker and node |
| x86-64 | arm64 | linux, macos, windows | unverified: the same WebAssembly under node there; no check runs on arm64 |
| x86-64 | arm64 | browser, worker | unverified: the same WebAssembly under a browser there; no check runs on arm64 |
| x86-64 | arm64 | bare | unimplemented: a host with no system under it: host.ts answers for a page, a Worker and node |
| x86-64 | riscv64 | linux | unverified: the same WebAssembly under node there; no check runs on riscv64 |
| x86-64 | riscv64 | macos | excluded: macOS runs on no RISC-V machine |
| x86-64 | riscv64 | windows | excluded: Windows is released for no RISC-V machine |
| x86-64 | riscv64 | browser, worker | unverified: the same WebAssembly under a browser there; no check runs on riscv64 |
| x86-64 | riscv64 | bare | unimplemented: a host with no system under it: host.ts answers for a page, a Worker and node |
| arm64 | x86-64 | linux, macos, windows, browser, worker, bare | unimplemented: a translator for arm64 programs: src/ reads x86-64 (elf.rs refuses another machine's) |
| arm64 | arm64 | linux, macos, windows, browser, worker, bare | unimplemented: a translator for arm64 programs: src/ reads x86-64 (elf.rs refuses another machine's) |
| arm64 | riscv64 | linux, browser, worker, bare | unimplemented: a translator for arm64 programs: src/ reads x86-64 (elf.rs refuses another machine's) |
| arm64 | riscv64 | macos | excluded: macOS runs on no RISC-V machine |
| arm64 | riscv64 | windows | excluded: Windows is released for no RISC-V machine |
| riscv64 | x86-64 | linux, macos, windows, browser, worker, bare | unimplemented: a translator for riscv64 programs: src/ reads x86-64 (elf.rs refuses another machine's) |
| riscv64 | arm64 | linux, macos, windows, browser, worker, bare | unimplemented: a translator for riscv64 programs: src/ reads x86-64 (elf.rs refuses another machine's) |
| riscv64 | riscv64 | linux, browser, worker, bare | unimplemented: a translator for riscv64 programs: src/ reads x86-64 (elf.rs refuses another machine's) |
| riscv64 | riscv64 | macos | excluded: macOS runs on no RISC-V machine |
| riscv64 | riscv64 | windows | excluded: Windows is released for no RISC-V machine |

The implementation-ownership summary from `targets.ts --one` is:

No box and no terminal is made by anything but muk and prompt.

This describes container creation and native terminal attachment, not host
coverage. Browser console integration remains the page's responsibility.

## A translation kept

A translation is good for exactly what made it: the program's bytes, the translator's, the ABI between the code
and what runs it, and every option that changes the output. `src/identity.rs` makes one key of those
(`identity::Key`), and nothing is ever invalidated in place: what changes, changes the key. `src/cache.rs` keeps
translations under that key on a host with files (a directory private to one user, an entry published whole or not
at all, built once across threads and processes). In a browser the same rule is `madeBy` (`runtime/translate.ts`):
a copy is kept under the translator that made it and whether its memory is shared, and one kept under another name
is never read. Which programs are translated ahead and shipped is not sods' to say: ricebox puts them in its
layers, named by the translator's digest.

## The boundaries, and which are taken on

| The boundary | Who takes it on | Where it stands |
| --- | --- | --- |
| no x86-64 under the program | `src/`: the program made WebAssembly ahead of the run | done for static Linux programs; the lowering still reads its operands through a decoder that is not sods' |
| no Linux under it | [TSLinux](../tslinux), answering calls for the kernel-less mode | done in a browser and in node, in TypeScript and far from its bound, for what a program asks and for what a box's maker asks: namespaces of every kind but time's, mounts and how they spread, users and capabilities, cgroups that count processes, terminals, the filter (muk's corpus passes on it) |
| which host this is (a page, a Worker, node) | `runtime/host.ts` | asked in one place: node or not, its threads, shared memory, running apart, waiting, processors, what was said from outside |
| a host's clocks | `runtime/host.ts` (`steady`, `began`, `epoch`) | asked in one place: the Linux here reads none of the host's own (a test reads its sources for them) |
| a host's random bytes | `runtime/host.ts` (`random`) | asked in one place: `getrandom` and `AT_RANDOM`, `/dev/urandom`, the UUIDs `/proc` says all draw there |
| where bytes are kept, how they are fetched, their digest | `runtime/host.ts` (`kept`, `range`, `rangeNow`, `sha256`) | asked in one place: a browser's Cache Storage, its Range requests (waited for, or had inside a call in a Worker) and its SHA-256; a host with no store keeps nothing and says so |
| a program for another machine (ARM64, RISC-V) | nothing yet | `src/` reads x86-64 alone; the table above says so for each pair |
| a host of another system (macOS, Windows), natively | nothing yet | the same wasm under an engine there, `host.ts` answering for it; not checked, and without an engine not begun |
| no system at all | nothing yet | not begun |

## Its counts

These historical implementation-ledger estimates are not proved specification lower bounds;
[the runtime contract](../../docs/runtime-foundation.md) separates required work from interface-imposed copies and measurements.

A program made a module, in the translator's own instructions (callgrind, one machine, 2026-11-11). By hand, an
x86 instruction is about 550: scanned once, decoded once, its block and its function laid out, the 30 bytes of
wasm it comes to written, and what the whole program decides shared out.

| | 2026-11-11, morning | now | by hand |
| --- | --- | --- | --- |
| busybox whole (141,000 instructions) | 333 M | 301 M | 77 M |
| git, as it first runs (680,000) | 1.40 G | 1.29 G | 0.37 G |
| hello (3,900) | 20.5 M | 12.4 M | 2.1 M |
| allocations, busybox whole | 61,500 | 29,600 | a few hundred |

Where busybox's 301 M are, most first:

| part | instructions | what is over |
| --- | --- | --- |
| a walk (`find.rs`, `scan.rs`) | 57 M | 290 for each instruction walked: two passes over a function, each asking the map and the marks again |
| what each instruction means (`operand.rs` … `sse.rs`) | 52 M | every operand read through the decoder's instruction: a register's number and width looked up at each use |
| a function's control flow (`lower.rs`) | 39 M | 940 a block |
| its syncs and its bytes onto the module (`sync.rs`, `lower.rs`) | 29 M | each sync's place copied round, 60,000 pieces |
| the layout (`layout.rs`) | 22 M | 530 a block; twenty lists cleared for each function |
| finding, between walks (`find.rs`) | 20 M | sets and maps by address, where the code is one stretch |
| the decoder (iced), for the lowering | 19 M | a whole instruction built to read a few fields of it |
| the facts (`facts.rs`) | 17 M | functions decoded a third time for what registers they touch |
| copying, allocating, sorting | 33 M | |

What has gone since the morning: an instruction decoded again each time its function was walked again (a third of
all walking; now 16 bits kept by its address); the decoder in the walk at all (`scan.rs`: tables, checked against
it over every opcode); two tables made whole at the first instruction of every process (7.8 M, most of a small
program's translation); half the allocations; every reference sorted again at each round of finding. What it makes
is the same to the byte throughout (174 modules of 39 programs compared at each step), but for a function whose
symbol has no name, now shown as any with none.

Next, in the order of what is over: the lowering on an instruction of sods' own (operands already what the
lowering asks: a register's number and part, a memory operand's terms), decoded by tables as the scan is, so the
foreign decoder and its tables go from what a page loads; then a walk in one pass; then the layout and the syncs
on lists that are not cleared.
