# Legacy interrupt and time profile

Select `legacyClock: true` in [the protected-entry machine](../cpu/README.md).
The guest programs private I/O ports; no host time, host interrupt, JavaScript
instruction interpreter or device callback supplies guest results. The default
machine and the separate physical-memory and ELF entrances are unchanged.

## What makes time pass

* One retired ordinary instruction costs one PIT input tick. A nonempty REP
  costs one per **retired element**, and an empty REP costs one. Faulting or
  unsupported instructions, IRQ entry, translation, cold linking, JS waits
  and reads of machine state cost none. These are **virtual** ticks, not host
  CPU cycles or a promise of the PIT's wall-clock frequency.
* At an instruction/element boundary: commit old work and its elapsed ticks;
  observe any requested interrupt window; if the guest has IF set and no
  STI/MOV-SS shadow, accept the highest eligible request before executing
  another instruction. HLT retires once, saves its successor PC and blocks
  with no time elapsing. An eligible wire makes a blocked CPU runnable.
* `cpu.clock()` returns unsigned `ticks: bigint`, `nextPitEdge` (positive
  ticks **from now** to the next timer rise, or null), and the number of IRQs
  that actually entered guest handlers. It returns null when disabled.
  A stopped single owner may call `advanceTicks(n: bigint)` then `run()`.
  Addition past 2^64−1 is refused unchanged; executing at the exhausted
  horizon stops as `clock-limit`. `setIrqLine(pin, high)` changes one
  external wire; pin 0 belongs to the timer and pin 2 to the slave PIC.
  No asynchronous changes while a run is in flight.
* The normal cached Wasm unit is admitted whole if its charged work fits
  before the next eligible edge. Near that edge the CPU may link a one-op
  variant, not a JavaScript per-instruction polling loop. A temporary short
  variant does not exclude a full warm unit later. A finite REP works in
  verified memory spans up to an eligible edge, retaining exact registers and
  the unmodified suffix; it need not walk a page once per byte. Coalescing
  multiple periodic edges is constant work, independent of the number of
  elapsed periods. The host's unit budget changes yield points, not ticks.

## Devices and actual delivery

[PIT](pit.c): channel 0, binary, fixed gate high, one-shot terminal count
(mode 0) and rate generator (mode 2, including its documented alias). Supports
low, high, low-then-high and count-latch reads/writes; 0 encodes 65536 and a
mode-2 divisor of 1 is refused. The first pulse loads an initial count; a
periodic replacement takes effect on reload. After mode-0 terminal count the
counter keeps wrapping without producing another edge. No speaker, BCD,
read-back, other timer channels, or implied wall-time synchronization.

[PIC](pic.c): edge-triggered 8259A master/slave, fixed priority, 8086 mode,
standard ICW1–4, eight-aligned vector bases, masks, IRR/ISR read selection,
normal and specific EOI. Slave INTR feeds master IRQ2. A latched request may
wait behind IF, a shadow, an IMR bit or a current in-service priority.
Repeated edges on the same already-pending IRQ coalesce. Port width is byte;
unimplemented chip commands stop as unsupported. x86 IN/OUT checks IOPL or
the guest TSS I/O bitmap; the bitmap never grants any real host access.

[CPU gates and IRET](../cpu/irq.c) use guest IDT/GDT bytes and the guest stack.
Supported: protected 32-bit same-level and 64-bit interrupt/trap gates,
same-level or 64-bit ring 3→0 (TSS RSP0), 64-bit IST and IRETQ back to the
outer stack. The 64-bit frame takes the aligned target stack and saves original
SS:RSP. Interrupt gates clear IF, trap gates retain it. An IRQ after a nonfinal
REP iteration saves RF=1 in the frame rather than altering handler FLAGS.
No 16-bit/task gates, LDT/conforming or compatibility transitions, protected
32-bit privilege switch, APIC/NMI, DMA, exception-delivery escalation, UART,
or claim of a booting Linux system. Synchronous faults still stop at their
existing boundary rather than being automatically delivered as hardware IRQs.

Run the [portable and real KVM gates](../cpu/README.md#reproduce-from-the-repository-root).
The hardware witness uses the guest's port writes, an in-kernel PIT and two
PICs and the CPU's actual interrupt frame/IRET. During the finite REP probe,
seven independently single-stepped elements retire, the physical vCPU waits
at that legal boundary for the real timer to raise PIC IRR0, then resumes.
This is distinct from normal unstepped timing. An execution breakpoint at
the last HLT observes its arrival; the preceding HLT genuinely slept and
woke. The evidence compares guest state and bytes, not physical latencies.

Sources: [Intel 8254 mode definitions](https://www.scs.stanford.edu/23wi-cs212/pintos/specs/8254.pdf#page=10),
[Intel PCH 8259 register reference](https://www.intel.com/content/dam/www/public/us/en/documents/datasheets/9-series-chipset-pch-datasheet.pdf#page=403),
[Intel SDM 64-bit gates](https://cdrdv2-public.intel.com/874240/325462-090-sdm-vol-1-2abcd-3abcd-4.pdf#page=3355),
[Intel SDM vol. 3B §19.3.1.1, saved RF](https://cdrdv2-public.intel.com/843857/253669-sdm-vol-3b-dec-24.pdf#page=153),
[Linux KVM API](https://docs.kernel.org/virt/kvm/api.html).
