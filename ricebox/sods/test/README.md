# Sods tests

Start with the tests closest to the behavior you are reviewing.

| Check | What it observes |
| --- | --- |
| [Rust unit tests](unit/) | Instruction effects, memory permissions, and ownership rules without host scheduling. |
| [Runtime tests](runtime/) | Generated Wasm and the public SDK. The harness assembles real ELF programs and can compare their output with native Linux. |
| [Installed-package tests](installed/) | A fresh offline installation, not imports from the source checkout. |
| [Original shells](stock.md) | Pinned BusyBox and Bash inputs with native Linux, Node, and the optional browser witness. |
| [Machine tests](machine/) | The separate full-system target, not a test of the userspace package. |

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
make compiler
taskset -c 0 node test/timing/direct.mjs "$PWD" 32
```

Each [sample](timing/direct.mjs) runs in a fresh Node process. The clock
starts at `createElfRunner(compilerBytes)`, after the SDK and ELF have
been read. First write is the first guest stdout callback. Exit is when
`runElf` resolves. All runs check stdout and status 37 against native Linux.
The output records the compiler and ELF hashes and the individual samples.

Reference run of source revision `e54409801bc74fbf7a916902eedf33605454614c`:
Linux x86-64, AMD EPYC 9V74, CPU 0, Node 24.24.0 (V8
13.6.233.17-node.66), Rust 1.91.1. Official compiler SHA-256
`ca294fa4dbb94ea132fe60b7c9c8aa18add9d11f46647be3b78b40d05cd7ec64`.
Each cell is p50 / p95 in ms over 32 starts. The p95 is the nearest-rank
value from the reported raw sample rows.

| Guest | Runner ready | First stdout | Exit |
| --- | ---: | ---: | ---: |
| Write and exit | 4.344 / 5.388 | 9.500 / 12.261 | 10.199 / 13.045 |
| Write, 3,072 NOPs, exit | 4.154 / 5.462 | 9.018 / 12.612 | 10.042 / 13.969 |
| Write, 1,500 dependent ADCs, exit | 4.417 / 6.591 | 9.775 / 14.354 | 11.163 / 16.474 |
| 4,080 ADDs per lap, 4,096 laps, indirect return to the lap | 4.474 / 6.363 | 219.260 / 277.366 | 219.615 / 277.636 |
| Eight indirect scans of a 6 MiB zero-filled extent with one changed word | 4.280 / 5.270 | 16.219 / 21.882 | 16.428 / 22.122 |

For the repeated ADD guest, 4,080 counts only the ADDs. A complete taken
lap also retires DEC, JZ, and the indirect JMP. The final lap does not take
that JMP. When diagnosing this workload, count complete laps and partial
stops separately. A grouped ADD span does not establish that the loop
backedge runs in the same body.

## Steady finite grants

The [finite-grant harness](timing/steady.mjs) times `owner.run` through
the source-level interface after preparing and warming up the owner. Cold
launch and the requested region compilation are outside the timed interval.
Each sample measures exactly 240,000,000 guest retirements after a
6,000,000-retirement warm-up. The loop runs four dependent 64-bit ADDs,
DEC32 or DEC64, and JNZ. At the end it writes live registers and flags;
the harness checks that output and exit 37 against native Linux.

```sh
taskset -c 1 node test/timing/steady.mjs compiler.wasm 32 whole 16
taskset -c 1 node test/timing/steady.mjs compiler.wasm 32 capped 16
```

On the same compiler and host, the whole-grant DEC32 and DEC64 results
were 3.886 / 11.888 µs and 4.051 / 15.773 µs (p50 / p95, 16 owners).
These are costs of applying a composed affine transformation. The engine
accounts for every guest retirement, but does not physically repeat the
four ADDs 40 million times. Report this case as elapsed time for one grant,
not as an instruction latency or a general throughput figure.

With a cap of 8,192, the same measured retirement count took 29,297
calls. DEC32 took 17.706 / 43.918 ms and DEC64 took 16.684 / 44.339 ms,
including those calls. The engine counted 239,941,406 of 240,000,000
retirements as compiled in each capped sample. Compiled retirement is not
proof that the full-lap body handled all of it.

## First command output: matched cold and warm measurements

This test measures a real `bash --noprofile --norc -c` from the pinned
Ricebox 0.0.1 package. It does **not** time an interactive prompt, Debian
boot, native application startup, or package installation. Each trial starts
Chrome with an empty profile and creates a new dedicated Worker and Image.
Its second run reuses the Image, not the guest's memory, registers or nonce.
The first line must contain the fresh nonce. Both runs must then produce the
complete original stdout/stderr and exit 37.

Build both user-mode compilers with the same toolchain; pass the matching
source directory from each checkout. From the repository root:

```sh
python3 ricebox/sods/test/package-profile.py "$GUEST" --timing-inputs "$INPUTS"
node ricebox/sods/test/timing/run.mjs \
  --elf "$INPUTS/bash" --grants "$INPUTS/files.json" \
  --before-src "$BEFORE/ricebox/sods/src" --before-wasm "$BEFORE/target/sods/sods.wasm" \
  --after-src "$AFTER/ricebox/sods/src" --after-wasm "$AFTER/target/sods/sods.wasm" \
  --chrome "$CHROME"
```

`GUEST` is the offline release's `payload/guest` and `INPUTS` must not
already exist. The runner reports individual paired trials so startup phases,
time to the first verified line, and time to observed exit can be compared
without summing overlapping spans.

The summary separates browser start, Worker start, the first byte inside
the Worker, the verified line observed by the page, and observed exit.
Keep the compiler, module, ELF and grants hashes with the measurements.
These browser numbers are not interchangeable with the direct SDK test.
