# Funded Linux user requests

The declared long-mode user `SYSCALL` binding saves the exact successor
in RCX and the incoming user flags in R11. The first authorized operation
is a core Request: it captures the syscall number and six Linux ABI
argument words in RDI, RSI, RDX, R10, R8 and R9 order. The authentic
executable image and its memory owner must match. The source projection
and request are checked before execution; the adapter uses the core
Wasm projection for the link/flags snapshot, without retiring a separate
guest instruction. No privileged kernel code or host syscall is invoked.

A zero grant makes no offer. A funded grant debits one and retires zero,
freezes the complete prestate, and withholds RCX, R11, RAX, RIP and thread
changes while the core ticket is outstanding. No mutable CPU/memory
borrow is available in that state. The same captured ticket can
acknowledge the chosen service once; the owner publishes the complete
CPU and thread update together with no new debit and one retirement.
Regranting while pending, foreign or consumed offers, and unresolved
services publish nothing. Unresolved service numbers are not fabricated
errors or successful process exits.

The modeled thread services are Linux syscall 158 operation 0x1002
(`arch_prctl(ARCH_SET_FS, base)`) and syscall 218
(`set_tid_address(address)`). The syscall number and arch_prctl operation
use the low signed 32-bit words. The first installs the full lower-LA48 FS
base, or returns -EPERM without changing it. The second registers the
full pointer, including zero to clear; it does not dereference the pointee
and returns the owner's positive virtual TID. This model does not claim
kernel privilege-state or interrupt semantics or exit-time clear/wake.

## Bounded process completion

From a static ELF snapshot, `UserTask::prepare` installs the existing
private stack and initial RIP. A validated no-interpreter static PIE
starts with its original PT_LOAD bytes and zero fill; the constructor
does not apply its relative relocations. It takes an explicit total
output-byte limit. This constructor
does not add a second executor. It binds the same checked word ranges and
frontier requests to the one task owner. A live thread supplied directly by
a caller does not acquire a process output or exit authority.

With this authority, `write` (1) can complete a positive-length,
fully readable and in-budget snapshot to fd 1 (stdout) or fd 2 (stderr).
No host descriptor or borrowed guest bytes are given to an embedder.
The matching acknowledgment returns one owned byte event, returns the byte
count in RAX, and publishes the saved link/flags/next RIP with one retirement.
The authority of a later byte cannot be inferred from a readable first byte.
If descriptor, capacity or read authority is missing, the pending offer remains
frozen, with no partial output or second fuel debit. These are typed admission
stops, not claims about general Linux short writes or guest errnos.

`exit` (60) and `exit_group` (231) finalize this single task only with no
registered clear-child-tid action. The terminal observation is the low eight
bits of the status; there is no RAX reply or subsequent user RIP. A terminal
task cannot reenter a checked range, mutate the live state, or acknowledge
the consumed offer again. The core's internal scope end is not a process exit.

The conditional contract excludes zero-length writes, host I/O or sinks,
stdin, pipes, a namespace, multiple threads, signals and registered exit
cleanup. It is not a JS package or machine-boot interface.
`tests/user_process.rs` compares identical tiny ET_EXEC bytes to an
independent Linux process: 13 used/retired, binary stdout and stderr,
exit 37 with trailing bytes not run, both exit encodings and funded splits.
`proof/OwnerProcess.lean` checks the output/termination laws on the
abstract owned snapshot, not ELF parsing or Rust.

## Current-PC entry

`UserTask::grant_current` requires only fuel and the existing preparation
limits. From the task's actual RIP, the Compiler reads the remainder of one
immutable executable load through the typed decoder until the first edge.
No symbols or preselected PC ranges are part of the input. It compiles the
complete recognized quiet prefix once and the Verifieder independently
binds all covered instructions and actual Wasm graph to that same image.
The same task retains this checked cover across short grants; one funded
slice is one existing WordCut evaluation, not an instruction dispatch.

Only when fuel remains after the quiet prefix may a decoded SYSCALL be
compiled and independently verified as the existing one-ticket frontier.
An unsupported edge is reported at the exact current RIP, with the paid
prefix already committed, not as an x86 fault or a second execution path.
The scalar profile covers flag-independent quiet effects, including
logical instructions whose AF output is unspecified. The owner and a
resumed checked WordCut carry the same flag facts: preserving a flag
does not resolve it; a known arithmetic result can define it again.
State reports and explicit owned WordCuts expose only typed facts. The
full raw word and raw mutable borrow require every bit to be known.
A funded SYSCALL cannot capture an unresolved flag into R11; explicit
nonquiet frontiers also reject partial flags until their observations
can be proved. Vector/other effects, arbitrary raw reentry, and an end
beyond the authorized load remain outside the automatic path. A
preparation-cap rejection cannot take an individual-instruction route.

Preparation reports actual scanner bytes, source bytes per artifact,
checked word span/term counts and emitted Wasm sizes separately from
guest fuel and evaluator work. A zero grant starts neither scanner nor
preparation. A retained checked word permit incurs no new preparation,
even when the next call sets a different limit. The initial scan takes
at most 15 bytes for each accepted cell plus the first boundary or rejected
cell; borrowing the complete immutable slice does not read it all.
For N quiet cells the existing all-interval representation has
N(N+1)/2 spans and is bounded by its explicit limits. Derivation may walk
more intermediate nodes than emitted live terms (up to cubic work in N
for this existing bounded builder); this is not a linear-time whole-ELF
compiler. There is at most one word interval and one request per grant.
The independent Linux test strips all ELF symbols at link time.
`proof/OwnedCurrentCut.lean` covers exact funding, stop rank and splitting.

The pinned Bash example issues the actual `0f 05` at `0x5192d5`.
The owned operation installs FS base `0x5a4b18` and returns zero with
RIP and RCX both `0x5192d7`, and R11 equal to the saved incoming flags.
It reaches the real vector-bank input at `0x513e71` after exactly 50,299
used and retired. This is neither Bash I/O nor a process exit.

The standalone native Linux comparison calls only its own process ABI
and matches the saved and returned registers and FS sentinel.
Native tests and the user-owner tests cover ARG/return widths, denial,
no memory write on registration, and incorrect/replayed/pending offers.
V8 executes the actual checked projection at three instruction addresses
for 192 calls with 3,264 exact word comparisons. The replay runs the same
Wasm bodies in an independent test envelope. `proof/OwnerRequest.lean`
covers entitlement, freezing, one-shot commit and rejection in the
abstract protocol; it does not prove Rust or actual x86 hardware behavior.

```sh
RUSTFLAGS=-Dwarnings cargo test --locked --offline --test linux_thread --test syscall_owner --test user_process
RUSTFLAGS=-Dwarnings cargo test --locked --offline --test compiler actual_wasm_projects_syscall_return_pc_and_flags_snapshot
lean -DwarningAsError=true proof/OwnerRequest.lean
lean -DwarningAsError=true proof/OwnerProcess.lean
```
