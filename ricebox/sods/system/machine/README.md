# Sods machine source

This contains the freestanding C VM's source closure from the same repository
at c701498d69e49bb67b490b8c8fe2d2eef00d0718, plus its I/O boundary change.
There is no kernel, translated Linux instruction stream, emitter binary,
SDK, or third-party source in this directory. Linux owns syscalls.

- vm/: boot, CPU/MMU, trap and device implementation, Wasm entry and I/O test.
- machine-abi/: C contract with the instruction emitter and runtime.
- artifact/: the C provider's object/index/extent parser.
- support/: numeric types, bounds arithmetic, and SHA-256.

Build with WASI SDK 34.0 clang; run the permission/device oracle with a native
C compiler:

    make -C ricebox/sods/system/machine/vm wasm WASM_CC=/path/to/sdk/bin/clang
    make -C ricebox/sods/system/machine/vm check

This uses the same C machine ABI as the pinned emitter. The non-PCI direct
boot profile connects COM1, PIC/PIT and CMOS. It explicitly registers only
the absent legacy UART and DMA pages, PCI config probe coordinates, Fintek
index/data ports and i8042 data/status/command bytes. An accepted write does
not mutate a device; an accepted read returns all ones in that transfer
width. I/O privilege, outstanding handshakes and unknown ports are still
enforced. In particular there is neither an unhandled-port default nor a
CF9 reset port. The runtime cannot perform a host I/O instruction.

The paired builds and their artifact tests share a single machine path. The
test of the historical C source/payload is for provenance, not a fallback
or distro selection policy.
