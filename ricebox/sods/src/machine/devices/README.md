# Physical media and COM1

These are optional **machine** ports, not file descriptors, a guest console
emulator, or a Linux boot path. The Wasm CPU performs real guest loads and
IN/OUT. The JavaScript adapter can copy a supplied frame, pass a byte,
or acknowledge an existing request. It does not decode guest instructions,
walk guest memory, emulate registers, or decide what the guest will print.

## One transaction at a time

Pass `pageSource:{first,count}` (4-KiB **physical frame numbers**) and/or
`serial:true` to the constructor returned by [openMachine](../cpu/index.mjs).
The source lies wholly within allocated RAM, after the supplied boot prefix;
unbacked pages are not implicit zeroes. Options are fixed for this machine.
With neither option the normal machine has no device endpoint.

* `await machine.run()` may return `{status:'device',request,...}` at a real
  guest boundary. A **physical-page** request contains one `frame` and
  `length:4096`. Call `devices.reply(request, privateUint8Array)`. The adapter
  accepts exactly 4096 bytes, copies once to the preselected frame, and does
  not retain the input. The guest retains all later writes. An absent frame
  can be instruction bytes, a page table, ordinary data or an IRQ stack:
  this stop is not a guest page fault. A GPA outside RAM remains a bus stop.
  `physical8` reports −8 for absent media without initiating a transfer.
* A **uart-tx** request is one actual COM1 byte. The OUT has already retired;
  retrying an outstanding request cannot run it twice. For a synchronous
  wire **after full drain**, `devices.reply(request,true)` releases it. For
  an asynchronous wire, `devices.beginTransmit(request)` takes the character
  into the shift stage and returns a **uart-drain** ticket. Only acknowledge
  that ticket once the wire is drained. In between, THRE can be 1 while
  TEMT is 0, and one more guest byte fits in the holding register. If that
  byte is waiting, `run()` returns the same drain ticket until completion.
* `devices.receiveCredit()` returns **uart-rx** when the one-character
  receiver has space, or null if not. Repeated offers of the same credit are
  equivalent. `devices.reply(credit,0…255)` installs that byte; the guest
  reads it from RBR. Never manufacture an input byte from a timer or a poll.
* A ticket is structured-cloneable: unique machine owner, positive 64-bit
  sequence, kind, and frame or COM1 port. Wrong owner/kind/payload, stale or
  duplicate replies return false without authorizing another transfer. IDs
  do not wrap; this endpoint requires Web Crypto for its owner identity.
  `devices.retire()` fences outstanding tickets and makes future `run()`
  report `retired`. A fresh machine has a different owner. Supply replies
  between run calls, not during link/dispatch. This is not an authentication
  boundary against a hostile JS embedder or an exactly-once external network:
  a sink must not transmit the same outstanding offer twice.

The optional source bitmap uses one bit per declared frame; RAM is allocated
once. No missing media is requested by scanning the frame set. A warm
installed page never needs another receipt, hash or page copy; once every
source frame is supplied, the source check bypasses the bitmap entirely.
On a missing physical input, retrying the current instruction may repeat its
bounded operand/page-table resolution; this is not disk caching or eviction.
REP retains already committed elements. IRQ entry retains the acknowledged
vector and the unwritten suffix of its at-most-five-word stack frame.

## UART profile

The external wire uses the **non-FIFO 16450-compatible** register bank at
0x3f8–0x3ff. LCR.DLAB selects DLL/DLM rather than RBR/THR/IER. No divisor or
scratch write is transmitted. The data lane respects the selected character
width (8N1 uses all bits); UART bytes are raw, including NUL, CR and LF. IIR
reports no FIFO. RX-ready precedes THRE. With the optional [PIC](../legacy/README.md),
MCR.OUT2 gates the device-owned IRQ4; its positive receive path enters the
guest's real IDT handler and returns through IRET. There are no active modem
inputs. Baud wall-time, malformed framing, break, loopback, FIFO thresholds,
DMA, dirty-page write-back, and block devices are not provided. Linux early
output [checks both THRE and TEMT](https://github.com/torvalds/linux/blob/v6.12/include/linux/serial.h#L21-L27);
[divisor configuration uses the other register bank](https://github.com/torvalds/linux/blob/v6.12/drivers/tty/serial/8250/8250_early.c#L117-L136).
See the [TI UART register map](https://www.ti.com/lit/ds/symlink/tl16c550d.pdf#page=33).
This evidence does not claim a physical 16550 chip, Linux boot or terminal UI.

Run the [machine CPU portable and KVM gates](../cpu/README.md) for the full
source/receipt matrix. The hardware gate uses a real KVM CPU, guest page
tables and a private Linux raw PTY; the PTY transports wire bytes, not the
UART register model. To run the optional cross-Worker replay from this
package directory after the KVM gate, use:

```sh
MACHINE_CPU="$BUILD/machine-cpu.wasm" KVM_UART="$BUILD/kvm-uart" \
  CHROMIUM_EXECUTABLE=/path/to/actual/chromium node test/machine/cpu/device-browser.mjs
```

Use the repository's installed Playwright dependency. The witness serves only
its own allowlisted loopback resources. It compares a fresh two-byte sequence
against the actual KVM/PTY run, and tests stale tickets crossing the browser
Worker message boundary. Missing hardware/browser is not a passing replay.

## Select a board: `ram-uart-pc-v1`

This direct-entry, uniprocessor board has **volatile RAM and no disk**. Select
it explicitly; it does not replace the unnamed CPU or either ELF/TSLinux
profile. For example:

```js
const make = await openMachine(compiler);
const machine = make({profile:'ram-uart-pc-v1', frames:256, physicalBits:39,
                      ram:seed, entry:0x10000n});
machine.profile.portOwner(0x3f8); // 'com1', from the live Wasm IN/OUT decoder
machine.profile.portOwner(0x1f7); // null, not a controller returning zero
```

RAM is [0, `machine.profile.ramBytes`); its optional `pageSource:{first,count}`
supplies pages **within** that RAM, not sectors. The other optional input is
`bootArgument`. Named options and `pageSource` must be local plain or
null-prototype records with their own fields. Unknown board options, including
disk/PCI attachment or peripheral overrides, are refused before copying RAM. No device may claim a GPA outside RAM.
There is no firmware enumeration, PCI configuration mechanism, ISA IDE,
virtio transport, persistent storage, or generic host-device passthrough.

The closed byte-I/O decoder routes **14 ports**: PIC 0x20/21 and 0xa0/a1,
PIT channel 0/control 0x40/43, COM1 0x3f8–3ff. Ownership of a port does
not imply every direction, width or mode is provided: see the [timer
contract](../legacy/README.md) and UART profile above. Unowned IN/OUT stops
as `unsupported`; unbacked memory stops as `bus`. Neither invents a read
value, retires the following instruction, or issues a storage receipt. These
are *model boundaries*, not the electrical open-bus response of every PC.

The portable CPU gate checks all 65,536 port numbers against the same
decoder the guest executes. The KVM gate runs a guest with a real in-kernel
PIT/8259 and a private binary PTY, then uses an independent VM without a disk
controller to observe actual I/O and MMIO exits without completing them.
Guest RAM arithmetic and real UART bytes are the positive controls. Run
`test/machine/cpu/device-browser.mjs --ram-uart-pc-v1` with the environment
above for the named board's real Worker reception, missing-port and bus tests.

**Linux is a separate acceptance.** Linux can unpack a cpio initramfs into
rootfs and execute its own `/init` without a backing block device; see
[upstream rootfs/initramfs](https://docs.kernel.org/filesystems/ramfs-rootfs-initramfs.html).
This board does not determine what its eventual userspace will mount or
install. No Debian image, initramfs, cmdline, firmware, kernel boot, or disk
installation is implied. A workload requiring an actual block device must
select a future board with genuine storage, not silently continue here.
