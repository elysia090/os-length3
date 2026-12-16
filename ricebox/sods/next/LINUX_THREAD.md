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

The owner currently supports Linux syscall 158 operation 0x1002
(`arch_prctl(ARCH_SET_FS, base)`) and syscall 218
(`set_tid_address(address)`). The syscall number and arch_prctl operation
use the low signed 32-bit words. The first installs the full lower-LA48 FS
base, or returns -EPERM without changing it. The second registers the
full pointer, including zero to clear; it does not dereference the pointee
and returns the owner's positive virtual TID. This model does not claim
kernel privilege-state or interrupt semantics, FS-relative x86 memory
translation, exit-time clear/wake, or other Linux services.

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
RUSTFLAGS=-Dwarnings cargo test --locked --offline --test linux_thread --test syscall_owner
RUSTFLAGS=-Dwarnings cargo test --locked --offline --test compiler actual_wasm_projects_syscall_return_pc_and_flags_snapshot
lean -DwarningAsError=true proof/OwnerRequest.lean
```
