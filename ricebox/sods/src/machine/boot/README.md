# 32-bit protected entry for a Linux x86-64 bzImage

The named [RAM and COM1 board](../devices/README.md#select-a-board-ram-uart-pc-v1)
has a second, explicit entrance. It starts the **protected-mode kernel code**,
not a firmware image, standalone ELF, Linux process or JavaScript kernel.
The model follows the [Linux x86 boot protocol, especially “32-bit Boot Protocol”](https://www.kernel.org/doc/html/v6.12/arch/x86/boot.html).

```js
const create = await openMachine(machineCpuWasm);
const machine = create({
  profile: 'ram-uart-pc-v1', frames: 20480, physicalBits: 39,
  linux: {image: bzImageBytes, initrd: initramfsBytes, commandLine: commandBytes},
});
const stop = await machine.run({maxUnits: 4096});
```

All three inputs are private Uint8Arrays. The latter two are optional; the command
is raw bytes, without an embedded or supplied trailing NUL. Do not mix this entry
with `ram`, `entry`, `bootArgument` or `pageSource`. No prior guest RAM is used.
The browser/Node adapter transfers bytes; [linux.c](linux.c) owns all fields,
physical addresses and the handoff. Per launch it receives a 145-byte header
window at 0x1f1, the bounded command, the protected image and the optional
initramfs: one transfer per nonempty range. It neither handles guest syscalls
nor scans, hashes or decompresses the whole image on its hot path.

* This below-4-GiB profile admits 64-bit high-loaded bzImage protocol ≥2.12
  with the required known header fields. The protected part starts after the
  declared setup sectors (zero means four). Only `syssize * 16` bytes go to
  RAM; setup instructions and any trailing file signature/padding do not.
  The relocatable image uses its aligned preferred address, or aligns 1 MiB
  if no preference is supplied. Fixed images use their declared address.
  The entire `init_size` workspace must fit. No relocation search.
* At physical 0x9000, a zero-filled boot_params contains the actual setup header
  extent through its short jump, loader type 0xff and the rewritten pointers.
  E820 describes 0–640 KiB usable, 640 KiB–1 MiB reserved, and the remaining RAM
  usable. The command at 0x20000 is capped by both the header and 65,535 bytes.
  An initramfs is page-aligned below both RAM end and the inclusive header limit,
  above the entire kernel workspace. The profile rejects rather than searching for
  a lower placement when the highest permitted page cannot satisfy this rule.
  An empty initramfs has zero address and length.
* The GDT at 0x7000 supplies flat CS=0x10 and DS/ES/SS=0x18, with PE on,
  paging/interrupts off, and ESI pointing at boot_params; EBX, EBP and EDI
  are zero. The guest itself loads any replacement GDT/IDT, page tables and
  interrupt controllers. No real-mode setup, BIOS/UEFI service, disk or host
  Linux service is supplied. Bounds/format checks do not authenticate input.
* In this entrance only, a supported synchronous #UD/#TS/#NP/#SS/#GP/#PF is
  delivered through the guest IDT. The actual interrupt/trap gate decides the
  target; the CPU pushes the faulting IP and the appropriate error code, and
  sets RF in the saved fault flags ([Intel SDM, Vol. 3B, “Resume Flag”](https://cdrdv2-public.intel.com/843857/253669-sdm-vol-3b-dec-24.pdf)).
  The [IA-32e interrupt rules (Intel SDM Vol. 3A §7.14)](https://cdrdv2-public.intel.com/835781/325462-sdm-vol-1-2abcd-3abcd-4.pdf#page=3299)
  apply as soon as LMA=1: even from 32-bit compatibility code, the CPU reads
  a 16-byte IDT entry, enters 64-bit code and pushes 8-byte words on the flat
  handler stack. IRETQ can return to a 32-bit compatibility CS. The same Linux
  client can repair a page, return using IRET and retry. Unsupported CPU
  operations and unowned I/O/bus stops are not converted into guest #UD.
  If entering the gate itself faults the model reports `exception-entry`;
  it does not model double/triple-fault escalation. The existing raw-RAM entry
  still returns a precise synchronous fault to its caller before IDT delivery.

## What has actually run

The portable machine suite runs two **independently assembled protocol clients**,
not a stock kernel. The hardware suite gives the same bytes and independently
constructed RAM to KVM. One guest installs its own tables, switches from protected
32-bit to long mode, handles a real #UD and recoverable #PF, then receives IRQ1
through the PIC and returns to its own final HLT. A second exercises protected
trap gates, selector #GP and IRETD. The optional real Chromium Worker compares
the former guest’s full 160-byte observation to KVM using fresh input.

A separate original-image command requires the unchanged
[Debian amd64 installer kernel](https://deb.debian.org/debian/dists/trixie/main/installer-amd64/20250803+deb13u8/images/SHA256SUMS)
whose SHA256 is `14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed`.
At physical 0x1000000 it executes its own startup code and replaces the
loader’s CS/GDT: 13 common full-register boundaries, 19 hardware single-step
boundaries to this handoff. The intermediate instruction after MOV SS is
not separately observable by hardware single-step. The same original kernel
then takes its own CPU-rejection path on both this model and a real KVM vCPU
with matching basic CPU features. It requests CPUID.1:EDX mask 0x07008161;
the bounded profile advertises 0x60. EAX=1 at its HLT, next IP 0x1b5eef8.
No CPU features are added to make the check succeed. This does **not** show
kernel decompression, initramfs execution, a Debian boot, or a shell.

From `ricebox/sods`, with the normal WASM_CC and BUILD set:

```sh
make -f src/machine/cpu/Makefile check-machine-cpu
make -f src/machine/cpu/Makefile check-machine-cpu-kvm
make -f src/machine/cpu/Makefile check-kernel-entry-original LINUX_IMAGE=/path/to/linux
CHROMIUM_EXECUTABLE=/path/to/chrome make -f src/machine/cpu/Makefile check-kernel-entry-browser
```

For the signed, unchanged installer kernel **and** initramfs together, see the
[pinned diskless Debian inputs and independent KVM reference](../../../test/machine/debian/README.md).
That reference reaches the installer’s own shell on hardware; it is not a
shell-boot result for the Sods machine.
