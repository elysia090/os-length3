# Pre-entry guest memory

`execution::memory::Memory::prepare` pairs one admitted ELF image with its
own static Linux startup stack and uses that same borrowed image as origin.
There is no executor or old fallback in this module. The initial file is
not duplicated; the stack materializes only its initialized suffix, and
no guest page is copied until its first write.

The admitted Linux page profile has disjoint mapped pages and uses R, RX,
RW, or no access. W without R, X without R, and nonwritable BSS are explicit
profile rejections, not fabricated page semantics. The aligned file prefix
and whole visible file page are backed by the file for file-only loads.
Writable BSS zeroes from the exact file boundary through its mapped tail;
a pure BSS page never reads bytes at its nominal file offset. The initial
stack is RW/NX. Execute permissions for page padding do not widen the
separate compiler's file-backed instruction authority.

Reads and writes first authorize the entire byte interval. Failure reports
the first inaccessible byte in address order (unmapped, permission or out
of the owner range); this is not CPU exception-priority logic. A write
batch preflights all byte ranges and sparse page capacity, then publishes
ordered writes without any partial state on a fault or capacity failure.
Distinct virtual pages and owners do not acquire mutable aliases merely
because they refer to the same file bytes. Capacity takes an explicit
private-page bound, not a hidden address-space-size threshold.

```sh
SODS_BASH_ELF=/path/to/pinned/bash RUSTFLAGS=-Dwarnings \
  cargo test --offline --locked --test memory -- --include-ignored
```

The native ELF oracle checks 28 exact bytes from the file/BSS boundary and
a cross-page BSS read. The pinned Bash test checks genuine entry bytes,
initial header, BSS, stack, and the untouched first RELATIVE destination.
It also checks an ordinary exact stack store; that store test is not a
CALL execution. The ELF self-relocator, guest remaps and host mappings, syscalls and
whole Bash are not run by this module. There is no wall-time result.
