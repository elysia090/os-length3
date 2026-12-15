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

An example on a Linux i7-10510U with Chrome 158.0.8127.88 and WASI SDK 34,
five paired trials (medians, ms). The baseline is commit `63ea350d`
(compiler SHA-256 `2c365180…`); the revised compiler is `5ba53eb5…`.
Both versions ran the same ELF and grants;
all five pairs improved at each boundary in the table.

| Wall-time boundary | Before | After |
|---|---:|---:|
| New browser process → first line observed | 606.2 | 525.6 |
| New Worker → first line seen by the page | 374.5 | 296.5 |
| New Worker → exit seen by the page | 421.3 | 329.3 |
| Reused Image, fresh guest → first line seen by the page | 35.9 | 32.8 |
| Reused Image, fresh guest → exit seen by the page | 41.9 | 37.9 |

Before the first line both versions needed 2,954 fragments. Scalar-register
imports fell from 53,172 to 11,145; generated fragment bytes from 1,481,670
to 1,041,583. The shipped compiler grew from 364,779 to 400,261 bytes.
These counts are not a timing guarantee. A dedicated Worker may compile a
fragment of at most 4 KiB locally; after 64 such compiles on one connection
it must give the event loop a turn before continuing that burst. Already
compiled code uses the existing process-local linker. This is not a wall-time
bound for a guest that keeps executing already linked code.

A second comparison on the same platform and workload concerns **sharing short
branch shapes within an Image**. Here the before compiler is `5ba53eb5…`,
and after is `01adca63…`. The same paired recipe above, using different
empty Chrome profiles, gave the following results (ms). Do not compare wall
times directly across the two separately collected experiments.

| Boundary | Before | After | Faster pairs |
|---|---:|---:|---:|
| New Chrome process → first line | 759.3 | 791.5 | 2/5 |
| New Worker → first line seen by page | 470.4 | 430.2 | 4/5 |
| Guest run → first line in Worker | 388.0 | 358.3 | 5/5 |
| New Worker → exit | 520.5 | 477.3 | 4/5 |
| Same Image, fresh guest → first line | 41.3 | 37.9 | 5/5 |
| Same Image, fresh guest → exit | 48.2 | 44.3 | 5/5 |

Paired savings for new Worker → first line were −7.7, 27.4, 41.9, 18.3
and 0.2 ms. This supports a guest/Worker improvement in this sample;
it does **not** establish faster whole-browser startup. Source ELF, namespace
grants, first fresh nonce, subsequent stdout/stderr and status 37 were checked
in all 20 executions.

Through the first line the guest still needs 2,954 site bindings. The
after version compiles and instantiates 2,753 fragment modules, versus
2,954 before. A fresh guest on the same Image compiles none, but still
instantiates 2,753 functions' modules for its own process state. By exit
this is 3,156 versus 3,406. Generated fragment bytes to first output fall
from 1,041,583 to 909,247 and function imports resolved from 11,816 to 4,676.
The compiler grows from 400,261 to 411,074 bytes.

Only a direct jump, a conditional jump, or a same-register TEST followed by
a conditional jump may use a shared shape. Each Image holds immutable edge
PCs, in 64-site pages of 24-byte records allocated only when needed (at
most 1.5 MiB plus a 4 KiB directory). Each process supplies its own register
globals, active slot and installed entry/return permissions; shapes contain
no guest-memory instruction. Cold template reuse is charged to the existing
burst budget. The ordinary queued-Stop test includes a 1,024-jump chain;
it does not impose a new scheduling deadline on fully linked warm code.
