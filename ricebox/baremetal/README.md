# Ricebox on an x86-64 UEFI machine

This directory starts a freestanding machine without a host kernel. Its first
witness is **after** `ExitBootServices`: on its own stack the machine checks
64 KiB of RAM it owns, then prints the memory-map counts on COM1. It neither
installs an OS nor boots Sods, Muk, an x86 ELF, or Linux.

On a Linux build host with Clang, GNU binutils with the `i386pep` emulation,
a C compiler, make and Python 3:

    make all check
    make smoke

The second command needs QEMU system x86 and raw x64 OVMF firmware. The test
uses TCG; the ESP and variable store are disposable copies, network is disabled,
and no host disk is attached. If firmware isn't detected, set `OVMF_CODE` and
`OVMF_VARS` to a matching pair of raw files. `QEMU` and `QEMU_DATA` override
the executable and its firmware search directory. Set `VM_RAM_MB` to vary RAM.
The expected serial line starts with `ricebox: boot-services=off` and ends in
`owned-bytes=65536 ram-check=ok`. The descriptor and page counts vary.

## Boundary

* `main.c` / `boot.c`: reserve 16 pages of loader data, obtain a fresh map
  and exit immediately using its key. A stale key retries; an oversized map
  (>64 KiB), a malformed stride or a repeatedly stale key fails closed.
  The image keeps the map; no post-exit code calls EFI.
* `enter.S` / `machine.c`: switch to an image-owned stack, validate the
  reserved range, clear its bytes and read back writes at its two ends.
  Count conventional pages in firmware's actual descriptor stride; don't
  reuse arbitrary firmware memory. Report through the PC's 16550 COM1.
  This profile does not claim serial discovery or Secure Boot signing.

The [UEFI Boot Services contract](https://uefi.org/specs/UEFI/2.11/07_Services_Boot_Services.html)
defines the map key, descriptor stride and exit boundary. The Wasm engine
and Sods' host services are separate: this witness does not replace
[Sods](../sods/) or the Linux ABI [Muk](../muk/) needs. VM boot is not a
test on a physical mini-PC.
