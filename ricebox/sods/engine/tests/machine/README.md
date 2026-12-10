# Flat protected CPU entrance

The optional protected-machine target builds a second, zero-import Wasm
module. It is not the Linux ELF engine, a Linux kernel loader or a PC board.
The existing `openMachine` loader accepts this module unchanged:

    make protected-machine-check MACHINE_ADAPTER=/path/to/src/machine/cpu/index.mjs

Each WebAssembly instance owns bounded, initially zeroed physical RAM. The
loader seeds the RAM and installs a flat 32-bit supervisor entry: IP is the
requested entry, ESI receives the boot argument, the other registers start at
zero, RFLAGS=2, CR0=0x11 and paging is off. The public segment, descriptor
table and task inspectors read the live initial caches: CS selector 8, data/stack
selector 16, flat 4 GiB segments, empty GDT/IDT and an unloaded task. Direct
loading goes through a one-shot sequence: allocate once, seed before boot,
then boot once. The public loader also binds its table once. No raw dispatch can run
until the entry and binding both exist. Rejected attempts leave the CPU and RAM
alone, and a physical byte outside RAM reports the public no-RAM value (-5).
This is a loader protocol: it rejects new raw seed requests, not previously
returned memory views held by a trusted embedder. The CPU directly decodes a small
register/branch subset and dword absolute EAX memory operations from that RAM.
In this mode `40..4f` are register INC/DEC, not REX prefixes.

One admitted instruction uses one dispatch unit. Retirement and the guest PC
advance only on completion. An absent fetch reports a bus boundary, an
unsupported encoding reports its start, and UD2 reports #UD without delivery.
A four-byte operand outside RAM does not partly update the register or RAM.
HLT retires and advances IP. CLI masks IF; an STI that enables IF delays an
interruptible-window request until one successor retires. Observing this window
neither injects an interrupt nor wakes a halted CPU.

The public loader accepts positive unit budgets only. Its zero-budget rejection
is distinct from raw `dispatchUnits(0)`, which leaves every guest field alone.
Work counters describe this direct backend; it does not emit compiled units.
Register/flags/control/descriptor/physical-byte and work inspection are available;
descriptor updates, paging, interrupt/exception delivery,
REP, timer, device bus, and Linux boot are outside this entrance. It is not a
replacement for a shipped machine profile.

For an independent hardware comparison set `MACHINE_FIXTURES` to the public
`test/machine/cpu/fixture.mjs` and `MACHINE_KVM` to the executable compiled from
its `kvm-core.c`, then run `make protected-machine-kvm` with those variables and
the same adapter. This requires x86 Linux, /dev/kvm and GNU binutils. The test
enters the actual assembled code at named 32-bit entry points, rather than
pretending to support the full descriptor-loading prologue. It compares all 30 architectural values emitted by that hardware witness (all
GPRs, IP, flags, CR0/2/3/4, EFER, CS selector/mode, both table base/limit pairs,
FS base) and guest bytes at both interruptible and halted boundaries.
