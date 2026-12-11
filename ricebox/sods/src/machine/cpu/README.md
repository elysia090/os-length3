# Protected-entry machine CPU

Give this component an initialized physical RAM image and a 32-bit protected-mode
entry address. The guest can load its own tables, enable paging, enter 64-bit
mode, and use its own kernel and user code. This is **not** the standalone ELF
loader, TSLinux, a host-kernel passthrough or a Linux boot result.

```js
import {openMachine} from './src/machine/cpu/index.mjs';
const create = await openMachine(machineCpuWasm);
const cpu = create({frames: 256, physicalBits: 39, ram, entry: 0x10000n});
const result = await cpu.run({maxUnits: 4096});
```

`ram` is a private Uint8Array copied once, synchronously, into bounded Wasm
RAM. Unseeded bytes are zero unless explicitly supplied through the optional
[physical-page / COM1 port](../devices/README.md). Multiple machines share compiled compiler code
only, never registers, RAM, TLBs, generated functions or stop state. No real
mode, BIOS or hidden kernel setup. This raw entry starts with flat cached 32-bit CS/SS/DS,
empty descriptor tables, paging off, flags=2 and ESI=`bootArgument` (default 0).
A separate [Linux bzImage entry](../boot/README.md) validates and places the actual
protected kernel/boot_params into RAM and sets the documented initial segments.

## Execution and boundaries

* [compile.c](compile.c) decodes up to 32 x86 instructions into an actual Wasm
  function. Arithmetic uses Wasm integer operations; short/near Jcc emit only
  their selected fixed predicate. Register moves, integer ALU, MOVZX, GPR and
  flags stack operations, LEA, TEST r/m16/32/64 with a register, immediate pushes,
  direct near CALL for a statically admissible target, same-ring near RET and
  protected 32-bit same-ring far RET, direct/register/memory jumps, CLI/STI/HLT and the
  privileged instructions below form the current subset. Reaching another legal
  encoding stops as `unsupported`: it is not silently executed, or reported as
  proof that the processor would raise an invalid-opcode exception.
* [cache.c](cache.c) owns warm dispatch. A hit matches the full PC, address-space
  generation and effective CS/privilege/shadow state against a live slot. Wasm
  calls that unit directly through its checked table. [index.mjs](index.mjs)
  links emitted bytes only at real misses; it does not decode guest code.
  [dependencies.c](dependencies.c) owns the validity of those slots as described below.
* [control.c](control.c), [segments.c](segments.c), [flags.c](flags.c) and
  [state.c](state.c) own virtual registers and their architectural effects:
  CR0/2/3/4, GDTR/IDTR, normal GDT code/data selectors, available TSS descriptor
  loading, FS/GS bases, SWAPGS, STAR/LSTAR/FMASK and 64-bit SYSCALL/SYSRET.
  The actual guest handles the service; the CPU does not look at its number.
  The bounded virtual CPUID advertises MSRs, PAE, SYSCALL, NX, 1-GiB leaves and
  long mode; vendor and configured 36–52 physical/48 linear address widths
  are guest properties, not host queries. It is not an ISA-level guarantee for
  arbitrary distributions. [Legacy timing/IRQ](../legacy/README.md) is opt-in.
  No FPU/SIMD, LA57, PCID, APIC,
  SMP, real mode, 16-bit code/stack, hardware task switch or debug stepping.
* [page-mode.c](page-mode.c) selects real 32-bit 4-KiB paging, legacy PAE, or
  four-level IA-32e on the [same walker](../paging.c). Legacy PAE snapshots four
  checked PDPTEs at the architecturally defined control transitions; it does
  not reread the directory pointers on a warm access. XD is reserved until NXE
  is enabled. Memory-mapped devices and memory types are not modeled.
* `run` returns `halt`, `budget`, `fault`, `bus` or `unsupported` (also `interrupt-window` on request or
  `clock-limit` at the enabled clock’s exhausted horizon), plus the
  current instruction address and fault vector/error. A budget counts unit
  invocations, not retired x86 instructions. In the raw-RAM entrance faults stop **before** synthesizing
  an IDT frame. A hardware witness may enter a guest-owned handler to report its
  frame; that does not imply raw-RAM mode delivered the exception. For the
  separate opt-in protected Linux handoff, see [guest-owned fault delivery](../boot/README.md).

## When a translation stays live

A unit depends on the **physical bytes actually decoded** and, with paging on,
the **virtual leaf actually used to fetch each span**. An x86 instruction may
cross a 4-KiB boundary; no unit subscribes to more than two physical spans.
The candidate is watched before publication too. A write between compilation
and installation can reject that candidate, never install a stale function.

With the optional [device endpoints](../devices/README.md), a typed physical-page or serial wait is reported as `device`, not a guest fault or an OS call.

* A RAM commit tests one private bit per touched 4-KiB frame (32 B per MiB of
  RAM). An unwatched frame costs no owner lookup. For a watched frame we
  inspect only its subscribers and test half-open byte intervals. Changing
  physical text through an alias retires all overlapping starts, not
  neighbouring code. This applies to scalar stores, REP, and the walker's A/D
  stores. An overlapping store may retire a unit even if the value is equal:
  no byte reread/hash on a hit. Guest code uses a serializing instruction
  before re-entering modified text ([Intel SDM vol. 3A §10.1.3](https://cdrdv2-public.intel.com/835754/253668-sdm-vol-3a.pdf#page=289)).
* [INVLPG](https://cdrdv2-public.intel.com/782156/325383-sdm-vol-2abcd.pdf#page=643)
  matches the old leaf in the current address-space generation, not its
  physical backing and not just a resident data-TLB entry. At most three
  four-way lookups cover 4-KiB/2-MiB/1-GiB leaves. Another 4-KiB subpage of
  the same large leaf can retire that whole leaf's unit subscribers; an
  unrelated leaf stays warm. Unrelated invalidations do not advance the
  global generation. A privileged noncanonical INVLPG is a no-op in 64-bit mode.
* There are 128 dispatch slots and one unpublished candidate. Each reverse
  index has 64 sets × 4 ways; a tag has five 32-bit owner words. Even a frame
  used by every slot costs at most 129 owner visits and two interval tests
  per owner, independent of RAM size. Replacement detaches only that victim's
  subscribers; reusing a dispatch slot first detaches its former memberships.
  The two fixed indexes use 20,608 B together; their 129 span records use
  another 2,322 B. The frame bitmap is additional. Capacity eviction can
  cause later recompilation; no unbounded retention or universal time bound.
* CR3 and modeled mode changes advance a 64-bit context; only its arithmetic
  wrap clears all bounded subscriber records before tag 1 is reused. In
  contrast, ordinary warm dispatch never validates physical bytes or walks
  page tables. These are single-owner rules: no DMA/SMP, PCID or guest OS
  correctness claim.

## What retires before a stop

An ordinary load/store or memory-destination ADD/OR/AND/SUB/XOR (16/32/64-bit)
checks its **entire** operand before changing application bytes, registers or
flags. [The RMW path](rmw.c) checks write permission even if the value would
not change, reuses that grant to read the old value, then commits bytes and
flags. CMP checks read permission. A preceding instruction stays retired;
page-table A/D effects are not operand bytes and need not roll back.

[MOVS/STOS](string.c) admit byte/word/dword/qword, with or without REP.
The model reads an entire source element before writing its destination. On a
fault, only earlier complete elements have changed memory and indices/count;
RIP still identifies the original instruction. Addr32 uses ESI/EDI/ECX, not
their 64-bit initial values. An empty REP touches neither operand. Valid runs
acquire page-sized spans instead of looking up every element; MOVS uses bulk
copy only when physical overlap preserves that element order. The ordinary
one-element and 147-element in-page copies both take two grants and one batch.

`await cpu.run({untilInterruptible:true})` requests the first available
maskable-interrupt window. An open window (`IF=1` with no STI/MOV SS shadow)
returns before delivering an interrupt. A repeated poll at this position does
no work; call `run()` to continue the **same** machine. The shadowed successor
is a one-instruction unit; a long REP can stop between its completed elements.
Ordinary execution does not poll a host or call JS for each instruction.
An interrupt-window observation is not delivery. For actual configured PIC/PIT
  wires, IDT frames, IRET and the optional guest clock, see the
  [legacy timing profile](../legacy/README.md).

**String ordering profile.** This virtual CPU uses elemental order; it
does not advertise ERMS/FSRM or Intel's model-specific fast-string control.
[Intel SDM vol. 1 §§7.3.9.2–3](https://cdrdv2-public.intel.com/843827/253665-sdm-vol-1-dec-24.pdf#page=195)
describes iteration and optional implementation-dependent grouping. That
description alone is not a byte-order theorem for two VAs mapping one physical
page. The hardware gate reports two distinct comparisons: ordinary native
Linux versus ordinary KVM on the same bytes, and real single-stepped KVM
versus this virtual profile at each element. On the reference Intel machine,
four of thirteen ordinary copies differed from elemental order. It also
exposed an interrupt window after 128 bytes where the virtual CPU exposed it
after one. Both windows described the observed prefix exactly; resuming either
finished the same 8192-byte fill. We do **not** claim matching unstepped
fast-string alias results or matching interrupt latency on arbitrary hardware.

## Reproduce from the repository root

```sh
make -C ricebox/sods -f src/machine/cpu/Makefile check-machine-cpu
make -C ricebox/sods -f src/machine/cpu/Makefile check-machine-cpu-kvm
```

The portable gate compiles and executes real guest assembly in Wasm; the
hardware gate executes the **same image** on a real x86-64 Linux KVM vCPU.
It requires a functioning KVM device and fails rather than silently skipping.
The gates compare registers, flag/condition matrices, guest-written bytes,
actual CPL0↔3 transitions, CR/EFER/descriptor states and selected real exception
frames. The code-life tests compare synchronized 4-KiB/2-MiB/1-GiB mappings,
text aliases, overlapping starts, page-table A/D changes, and more than 256
actual replacement choices. A separate test-only link seeds the administrative
epoch at its last value; real guest CR3 instructions exercise rollover without
pretending the hardware ran 2^64 times. The shipped module has no setter.
Neither replaces the packaged shell or stock-kernel acceptance.

Architectural references: [Intel SDM, instruction set and system programming](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html)
and [Linux KVM API](https://docs.kernel.org/virt/kvm/api.html).

A [pinned executable transition proof](../proof/README.md) separates cache/event invariants from concrete Wasm and real x86 traces.
