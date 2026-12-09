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
RAM. Unseeded bytes are zero. Multiple machines share compiled compiler code
only, never registers, RAM, TLBs, generated functions or stop state. No real
mode, BIOS or hidden kernel setup: boot starts with flat cached 32-bit CS/SS/DS,
empty descriptor tables, paging off, flags=2 and ESI=`bootArgument` (default 0).

## Execution and boundaries

* [compile.c](compile.c) decodes up to 32 x86 instructions into an actual Wasm
  function. Arithmetic uses Wasm integer operations; short/near Jcc emit only
  their selected fixed predicate. Register moves, integer ALU, MOVZX, GPR and
  flags stack operations, direct/register/memory jumps, CLI/STI/HLT and the
  privileged instructions below form the current subset. Reaching another legal
  encoding stops as `unsupported`: it is not silently executed, or reported as
  proof that the processor would raise an invalid-opcode exception.
* [cache.c](cache.c) owns dispatch. A hit requires a full PC, address-space
  generation, actual code-segment attributes and the versions of at most two
  fetched physical pages. Wasm dispatches through a checked function table
  until a real miss, stop or budget boundary. Only then does [index.mjs](index.mjs)
  regain control; it compiles and links emitted bytes, not guest instructions.
  The cache has 128 unit slots and 256 page tags, four ways each. Ordinary data
  writes test one private bit per touched frame; no range revalidation, code
  scan or invalidation occurs on an untracked page. The bitmap uses one bit
  per admitted frame (32 bytes per MiB of guest RAM). Writes to a tracked page
  change its generation. Invalidation after INVLPG is deliberately conservative
  for generated code; this is not a general multi-owner code-lifetime proof.
* [control.c](control.c), [segments.c](segments.c), [flags.c](flags.c) and
  [state.c](state.c) own virtual registers and their architectural effects:
  CR0/2/3/4, GDTR/IDTR, normal GDT code/data selectors, available TSS descriptor
  loading, FS/GS bases, SWAPGS, STAR/LSTAR/FMASK and 64-bit SYSCALL/SYSRET.
  The actual guest handles the service; the CPU does not look at its number.
  The bounded virtual CPUID advertises MSRs, PAE, SYSCALL, NX, 1-GiB leaves and
  long mode; vendor and configured 36–52 physical/48 linear address widths
  are guest properties, not host queries. It is not an ISA-level guarantee for
  arbitrary distributions. No FPU/SIMD, LA57, PCID, APIC, IRQ delivery, clock,
  SMP, real mode, 16-bit code/stack, hardware task switch or debug stepping.
* [page-mode.c](page-mode.c) selects real 32-bit 4-KiB paging, legacy PAE, or
  four-level IA-32e on the [same walker](../paging.c). Legacy PAE snapshots four
  checked PDPTEs at the architecturally defined control transitions; it does
  not reread the directory pointers on a warm access. XD is reserved until NXE
  is enabled. Device and memory-type semantics are not modeled.
* `run` returns `halt`, `budget`, `fault`, `bus` or `unsupported`, plus the
  current instruction address and fault vector/error. A budget counts unit
  invocations, not retired x86 instructions. Faults stop **before** synthesizing
  an IDT frame. A hardware witness may enter a guest-owned handler to report its
  frame; that does not imply this component delivered the exception.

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
frames. Neither replaces the packaged shell or stock-kernel acceptance.

Architectural references: [Intel SDM, instruction set and system programming](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html)
and [Linux KVM API](https://docs.kernel.org/virt/kvm/api.html).
