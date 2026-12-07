# Ricebox on an x86-64 UEFI machine

This directory starts a freestanding machine without a host kernel. Its first
witness is **after** `ExitBootServices`: on its own stack the machine checks
64 KiB of RAM it owns, then prints the memory-map counts on COM1. It does not
install an OS or boot Sods, Muk, an x86 ELF, or Linux. An optional second
image runs Ricebox's actual Cozaic compiler core after that same handoff.

On a Linux build host with Clang, GNU binutils with the `i386pep` emulation,
a C compiler, make and Python 3:

    make all check
    make smoke

The smoke test boots twice and needs QEMU system x86 and raw x64 OVMF firmware. The test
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

## Freestanding platform profile

The public surface is [platform.h](platform.h). RAM slices check both offset
and length without adding them first. Serial receive is nonblocking and can
return `NOT_READY`; serial transmit and block polling are bounded. The
optional block device is the *secondary* IDE master (512-byte ATA sectors,
28-bit addressing), not the boot ESP or a hidden file on the host. This is
one reproducible PC profile, not a claim that a mini-PC exposes legacy IDE.
There is no device discovery for NVMe/AHCI. Block writes are unsupported;
the RAM arena disappears on reset. There is no persistence guarantee.

In the first VM the device is absent. In the second the harness supplies a
fresh, randomly filled raw disk: the guest reads the entire first and last
sector after firmware exit. Its FNV-1a must match the host's calculation,
out-of-range LBA and RAM slices must fail, and the disk must be unchanged.
Both runs send an unpredictable byte to COM1 and verify its returned value.
Use a writable `TMPDIR` with a few MiB free for the VM files.

## Existing software: Cozaic's C-to-ELF compiler core

    make check-workload

This builds a second image from the **unmodified** compact compiler sources in
[Cozaic #246](https://github.com/elysia090/os-length3/pull/246), commit
`82c271bc4f9abb0936c221f2aa75d801c13281dc`, source tree
`676fcc7b8056c85a3fd4c58634d112fcad22fb76`. The build reads that Git object,
not files from your working branch; it does not require the merged PR. If a fresh
clone lacks the object, fetch `git fetch origin pull/246/head` from the repository
root, or point `COZAIC_REPO` at the **root** of an existing checkout that contains
the pin. No compiler source or firmware binary is vendored.

Here the real compiler is compiled to native x86-64 for **this** image; this is
neither a Wasm engine nor the full Cozaic CLI/preprocessor. Its static buffers
live in its image and this workload profile uses a 1 MiB stack; the 64 KiB RAM
handoff is not the compiler's total footprint. [cozaic.c](cozaic.c) supplies
`memcpy`/`memset` and passes C bytes from the secondary disk (u32 little-endian
length, then source) through the original `compiler_input/run/output` ABI.
No compiled object is embedded in the image. Binary stdout is framed by a header
and u32 object size; the host recovers the entire object from COM1.

The fixed program must produce exactly 880 bytes (ELF64 x86-64 relocatable,
SHA-256 `82c256f5c9a709856a44529af366b2e3d344f30373fe3007db5f95d34cf5fbbe`).
An independent linker links the bytes **on the x86-64 Linux test host**, where
the program must exit 37. Another boot varies the C after building the image
and crosses a storage-sector boundary; a third checks rejection of invalid C.
These tests execute the compiler after firmware exit, not a Linux guest or
the resulting ELF on bare metal.

For live byte-for-byte comparison of **both** successful programs against the
original import-free Cozaic Wasm under Node, pass `COZAIC_WASM=/path/to/cozaic.wasm`
to `make check-workload`. The reference test checks its SHA-256
(`866a98fb650e78fceb3292a567ac17ef69b74a7c1b6feaef01ef441c629589b7`)
before use. Without it, the fixed hash, two host link/run tests and error case
still run; no live Wasm comparison is claimed. The original artifact is built by
the pinned Cozaic `build.sh`; alternate Wasm toolchains may yield a different
binary and are deliberately refused by the live comparison.
