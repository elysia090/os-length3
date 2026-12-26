# Sods tests

Start with the tests closest to the behavior you are reviewing.

| Check | What it observes |
| --- | --- |
| [Rust unit tests](unit/) | Instruction effects, memory permissions, and ownership rules without host scheduling. |
| [Runtime tests](runtime/) | Generated Wasm and the public SDK. The harness assembles real ELF programs and can compare their output with native Linux. |
| [Installed-package tests](package/) | A fresh offline installation, not imports from the source checkout. |
| [Process test](processes.test.mjs) | One C program with processes, pipes, signals and `exec`, compared line by line with native Linux. It needs `gcc`. |
| [Original shells](stock.md) | Pinned BusyBox and Bash inputs with native Linux, Node, and the optional browser witness. |

From the Sods directory, run `make check-runtime` for the userspace runtime
suite or `make package-check` for the installed SDK. For one runtime test
after building the compiler:

```sh
make compiler
SODS_WASM="$PWD/compiler.wasm" node --test test/runtime/cross-plan-loop.test.mjs
```

The [handoff test](runtime/cross-plan-loop.test.mjs) is a small end-to-end
example: it compares real output with Linux, checks that only the loop
header is replaced, and rejects a compilation that finishes after its
request is stale.

## Instruction cuts, memory and I/O

[Eight small programs](runtime/algorithm-io.test.ts) use one contract.
Each loads records, stores one word per record, writes the result on fd 1
and a final marker on fd 2, then exits with 37. The cases cover a polynomial,
three periodic phases, capped 2-adic valuation, shift with POPCNT, variable
lap prices, subtractive GCD, quoted bytes with escapes and a Gray counter.
Independent results and native Linux check the arithmetic and streams.

An ordinary one-unit run records each PC, architectural state, memory prefix
and output callback. The entry-enabled owner must agree at every instruction,
at irregular grants including zero and at a whole grant. The public SDK
must deliver the same ordered callbacks. With externally owned memory the
same kernels also check exact data ranges in order, one-shot calls, short
transfers, EOF, output error and denial of the second load or store.
POPCNT has extra width, flag, memory and invalid-prefix tests.

```sh
make compiler
SODS_WASM="$PWD/compiler.wasm" node --test test/runtime/algorithm-io.test.ts test/runtime/verified-cut.test.ts
```

The [runtime suite](runtime/wasm.test.ts) includes the eight programs.
`make check` runs the [checked loop tests](runtime/verified-cut.test.ts),
including live scheduling hints, the long coupled recurrence, every entry
position of a quadratic threshold and re-entry with changed register values.
[Checked-cut tests](../src/exec/checked_cut.rs) also exercise
both subtraction arms at every start, rebind the read-only operands and
compare masked order with the real instruction flags.
[Memory tests](unit/system/pc.rs) use grants of one as the reference for
larger grants split at every boundary on local pages and translated RAM.
They check ordered overlap, partial REP retirement, interrupt deadlines,
page-table aliases and the first inaccessible scan element. They also
compare a data-dependent branch and join, a three-word alternating copy,
a staged backward copy, a repeated fill and two-source comparisons.
A rejected stream must stop at the first unsupported operation and
become eligible again when its code changes. [Graph tests](unit/jit/region.rs)
exercise out-of-order splits, successor replacement and epoch reuse.
[Scalar tests](unit/mem/scalar.rs) cover translation collisions,
permission changes, remaps and overlapping executable aliases. They
compare individual notifications with an interval store and check the
number of lines visited. [Index tests](unit/mem/index.rs) fill the
clock with recent hits, repeatedly bind overlapping plans and remove
dependencies from either ring by mapping or physical writes. They also pin
all but one slot and exercise sparse mapping IDs. [Machine tests](unit/system/pc.rs) distinguish permission probes from
committed fetches and check page boundaries and changed versions.
The [overlap tests](unit/mem/repeated.rs) vary direction, group size,
element size and alias distance against a direct read/write reference.

The [orbit tests](../src/solver/polynomial/orbit/tests.rs) compare
every answer with a direct lap-by-lap oracle: transients hit before, at and
after their end, periods one to six with budgets shorter than one period,
a nonzero word that first leaks at the last Cayley-Hamilton position, and
an LFSR whose period exceeds every gate. The
[coset tests](../src/solver/coset.rs) check all
small-width rows exhaustively and random 64-bit Newton rows against Pascal
addition.

## Machine and proof checks

- [Machine tests](runtime/machine.test.ts) check the handoff, grant splits,
  serial bytes and process isolation without external images. One guest
  builds its own tables and crosses from protected entry to a 64-bit
  user syscall and a protection fault. The same test checks the UART
  and saved exception frame at two grant sizes. [Rust tests](unit/system/pc.rs)
  cover paging, exception entry, timers, privilege changes and graph capacity.
- [Debian installer](debian/README.md) authenticates the stock kernel and
  initramfs, then drives the same public SDK. Run `make diagnose-debian
  DEBIAN_INPUTS=/path/to/inputs` for the short handoff test. Run
  `make check-debian DEBIAN_INPUTS=/path/to/inputs` for PID 1, two real
  shells and a child exit status over COM1. Both use explicit local inputs.
- `make check-proof` builds the [single-file Lean model](../proof/Execution.lean),
  checks the [runtime arithmetic lemmas](proof.lean) and runs the model's example.

## Distribution witnesses

The first product witnesses are the **unchanged** BusyBox and Bash from
Ricebox 0.0.1, not a substitute compiled with easier flags. The frozen
index/pack/member hashes and native expectations are in [package-profile.py](package-profile.py).
From the repository root, run it offline with Python 3 and zstd:

```sh
python3 ricebox/sods/test/package-profile.py /path/to/Ricebox/payload/guest --native
# Original BusyBox and Bash, fresh argv/empty env, native + Node Wasm:
python3 ricebox/sods/test/package-profile.py /path/to/Ricebox/payload/guest --sods-wasm ./target/sods/sods.wasm
# Add --chromium /path/to/chromium to include one isolated dedicated Worker.
# Add --expanded-root /path/to/that/same/unpacked/root for the independent census.
```

The optional Sods witness executes the same `sh -c` on each selected engine.
It checks fresh stdout, stderr after `>&2`, restored stdout, and exit 37.
The Python caller requires one matching nonce, the exact ELF and compiler hashes,
and an exit receipt from every requested engine. The optional browser launch is
not a filterable Node test. As a negative control, set
`NODE_OPTIONS=--test-name-pattern=unrelated` and pass `--chromium /nonexistent`;
the command must fail even under that filter.
Where only the two shells are at hand, `/path/to/guest` may also be a directory
with `bash`, `busybox`, `passwd` and `grants.json`. The same hashes apply.
It neither fetches a package nor substitutes a fixture. The two original
shells are user-mode witnesses, not a booted Linux kernel. The default synthetic suite does not require the package.

The executable-marked regular files in this release comprise 284 AMD64 ELF
files, 68 scripts, and 10 other files; aliases are not counted twice. All
284 ELFs are static PIE (`ET_DYN`, `DF_1_PIE`, no `PT_INTERP` or `DT_NEEDED`).
43 have `PT_TLS`; 216 exceed 1 MiB. The optional census checks headers against
the same index's paths and sizes, not every payload digest. Both witness
ELFs are separately authenticated byte-for-byte from their compressed packs.

Descriptor tests use Python 3's standard library to launch their native ELF
with three real, one-way pipes and a 64-slot limit. Node's default stdio
sockets have different access modes. Python is not used by the guest.

The short Linux x86-64 suite also uses util-linux `prlimit`. It gives only
the test process tree a one-byte core limit when the inherited hard limit
allows it. Expected native signals still reach the assertions, without
waiting for a piped system crash handler to save an intentional fault.
A hard limit of zero is kept as-is. The guest ELF, timeouts and machine
settings are not changed.

| Boundary | Acceptance |
| --- | --- |
| Small static `ET_EXEC` | The supported subset is in the [static-process contract](../src/process.md#exact-scope-and-limits). GNU as/ld process tests compare observable behavior to native x86-64 Linux. Unsupported forms must reject explicitly. |
| Packaged static PIE | First `busybox true`; then BusyBox `sh` and Bash must each return a fresh argument on stdout and stderr, with exit 37. Use these same original Linux ELF bytes and inputs on Node Wasm and a browser Worker. A successful synthetic program or native run is **not** a Sods pass. |
| External interpreter / libraries | The [distribution](../../distribution/README.md#prepared-code-for-the-inline-dynamic-vm) also exposes grants for main, interpreter and libraries. No ELF in the above shipped sample needs an external interpreter. The existing contract is a **separate migration requirement**, not solved by static PIE and not an implicit fallback. |
| OS boundary | In [explicit kernel-less mode](../../tslinux/README.md#entry-and-verification), the OS adapter owns process, syscall and VFS service. Sods owns x86 execution and memory access. In full-system mode the real guest Linux kernel owns these services. Running a user ELF is not evidence of Linux boot. |

The following are separate native debugger / ELF observations, not assertions
made by the replay script above. BusyBox (645,376 bytes) has 552 `R_X86_64_RELATIVE` entries; Bash (1,668,824)
has 3,518. The unmodified startup code writes its own relocations. On native
Linux the first BusyBox slot goes from `0x18940` at entry to
`load_bias + 0x18940`; Bash similarly relocates `0x16ce0`. Map the image and
start the guest; do not perform those relocations a second time in the host.
Native BusyBox `true` also uses TLS setup (`arch_prctl`), `set_tid_address`
and `exit_group`. That observed command path is not a complete syscall list.

For the pinned standalone filesystem witness, run `python3 ricebox/sods/test/package-profile.py GUEST --namespace-wasm PATH/TO/sods.wasm`. It verifies the original passwd member, native stat/read, fresh process isolation and definite versus unadmitted absence.


## Original shell receipt

From the repo root, run `python3 ricebox/sods/test/package-profile.py GUEST
--sods-wasm PATH/TO/sods.wasm --chromium /path/to/chromium` (one command).
`GUEST` is the original Ricebox 0.0.1 payload/guest directory: the index, packs,
two executable digests and granted passwd bytes are checked before launch.
Select just one with `--shell busybox` or `--shell bash`. A Linux/x86-64 test
host with Python 3.12 or newer, Node, Chromium and permission to create temporary user,
mount and PID namespaces is required for the three-way witness. The real
native executable runs in the staged root; the Wasm side receives only the
listed guest grants. This is an optional test, not a deployment requirement.
Success requires the precise native, Node and Worker receipt: ordinary output,
redirected error, ordinary output after restoring fd 1, and actual exit 37.
It is a standalone user-mode witness, not full-system Linux or dynamic linking.

The native comparator checks stdout/stderr bytes separately. Node and the Worker additionally verify the inter-channel callback order (1, 2, 1). To check timeout cleanup of the native test harness, run `python3 ricebox/sods/test/package-native-retirement.py` on the same Linux test host.


The bounded transport replay uses Node and a real Chromium Worker. A synchronous
write is physically blocked on its own ticket. Cancellation wins exactly once;
the real run acknowledges unwinding, then Node observes the exit event and
Chromium independently observes the Worker’s lifetime Web Lock release. The
same ELF starts with a fresh nonce before an actual late reply to the old
ticket. Short writes, errors and exit come from the running guest. This
optional transport needs shared memory; ordinary Sods execution does not.
This does not certify a TSLinux scheduler, desktop GUI, or arbitrary host routing.

## Direct SDK wall time

Build the compiler and run the timing harness from the Sods directory on
Linux x86-64:

```sh
make compiler runtime-test-fixtures
NODE_DISABLE_COMPILE_CACHE=1 taskset -c 0 node test/timing/direct.mjs "$PWD" 32
```

The fixture target emits the shared TypeScript test helpers used by these timing scripts.
Each [sample](timing/direct.mjs) uses a fresh Node process. The clock starts
at `createElfRunner(compilerBytes)`, after reading the SDK and ELF. Runner
ready is when that call resolves. First stdout is the first guest `write`
callback on fd 1, not a guest memory store. Exit is when `runElf` resolves.
The harness checks stdout and status 37 against native Linux. The output
includes the compiler and ELF hashes and the individual samples.

Measured on 2026-12-16 JST: Linux x86-64, AMD EPYC 9V74, CPU 0 pinned,
Node 24.24.0 (V8 13.6.233.17-node.66), Rust 1.91.1. Compiler SHA-256:
`d0e2e9c66bf6444e876a6789b09da1babc1d5dd4050189f600656b6ccfa330f8`.
Each cell is p50 / p95 in ms over 32 starts. The p95 is nearest-rank.

| Guest | Runner ready | First stdout | Exit |
| --- | ---: | ---: | ---: |
| Write and exit | 4.429 / 9.917 | 9.454 / 21.960 | 10.168 / 24.812 |
| Write, 3,072 NOPs, exit | 4.533 / 7.112 | 9.444 / 14.376 | 10.470 / 15.589 |
| Write, 1,500 dependent ADCs, exit | 4.328 / 13.361 | 9.461 / 24.585 | 10.764 / 27.618 |
| 4,080 ADDs per lap, 4,096 laps, indirect return to the lap | 4.392 / 6.861 | 15.273 / 19.541 | 16.147 / 20.471 |
| Eight indirect scans of a 6 MiB zero-filled extent with one changed word | 4.497 / 7.913 | 17.166 / 24.212 | 17.391 / 24.401 |

The NOPs and ADCs execute **after** first stdout. For the repeated ADD guest,
4,080 counts only the ADDs. Each taken lap also retires DEC, JZ, and an
indirect JMP; the final lap omits JMP. The region accounts for 16,723,967
retirements. In 16 separate instrumented launches, all of those retirements
used the same register-span route, with 12–13 invocations per launch.
Of the 4,096 laps in each launch, 4,084–4,085 each completed without an
intervening return. The remaining laps crossed a budget boundary. Those
counts are separate from the wall-time samples.

## Steady finite grants

The [finite-grant harness](timing/steady.mjs) times `owner.run` through the
source-level interface. Launch, region preparation, and warm-up are outside
the timed interval. Each trial measures exactly 240,000,000 guest
retirements after a 6,000,000-retirement warm-up. The loop contains four
dependent 64-bit ADDs, DEC32 or DEC64, and JNZ. At the end the guest writes
live register values and flags. The harness checks stdout and exit 37
against native Linux. The entry and compiled retirement counters are
reported separately and must cover the entire measured grant.
[Backend tests](runtime/register-loop/newton.test.ts) exercise the emitted
code with linked-only owners and the checked tape with entry-enabled owners.
The timing table below describes the earlier compiler revision.

```sh
export NODE_DISABLE_COMPILE_CACHE=1
for width in 32 64; do
  for mode in whole capped; do
    taskset -c 0 node test/timing/steady.mjs compiler.wasm "$width" "$mode" 16
  done
done
```

Same compiler and host as above. Each time is p50 / p95 over 16 owners.
At this sample size nearest-rank p95 is the slowest sample.

| Counter | Grant | Calls | Elapsed |
| --- | --- | ---: | ---: |
| DEC32 | Whole | 1 | 3.385 / 73.409 µs |
| DEC64 | Whole | 1 | 3.526 / 12.238 µs |
| DEC32 | Capped at 8,192 | 29,297 | 9.770 / 27.261 ms |
| DEC64 | Capped at 8,192 | 29,297 | 10.237 / 29.164 ms |

Whole grants apply a composed affine transformation, not 40 million
physical executions of each ADD. These are elapsed grant times, not
individual instruction latencies or a throughput estimate for loops
that must execute every operation. The capped measurements include all
calls. All 240,000,000 retirements were counted as compiled in every
trial. That counter alone does not identify the full-lap body.
