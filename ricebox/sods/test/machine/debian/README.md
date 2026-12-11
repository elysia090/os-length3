# Pinned Debian installer: inputs and hardware reference

This is the **diskless Debian Installer 13.8 amd64 initramfs**, not an installed Debian root filesystem. The artifact identities, original archive paths, three OpenPGP primary fingerprints, kernel command line, memory layout, serial configuration and expected guest output are in [pin.json](pin.json). They come from upstream Debian and the Linux boot protocol, never from an earlier Sods run.

## Authenticate the original files

Run from `ricebox/sods`. Python 3.11+, GnuPG (`gpg`, `gpgv`) and around 54 MB for inputs are required. Only the first command uses the network, and only when explicitly requested; no image, key or capture is distributed here.

```sh
python3 test/machine/debian/verify.py /path/to/debian-inputs --fetch
make -f src/machine/cpu/Makefile check-debian-inputs DEBIAN_INPUTS=/path/to/debian-inputs
```

The verifier checks all lengths and SHA-256 digests, the [Debian archive keys](https://ftp-master.debian.org/keys.html), the exact three valid signatures on the [snapshot InRelease](https://snapshot.debian.org/archive/debian/20261123T000000Z/dists/trixie/InRelease), its signed path/size/digest for the installer checksum manifest, and the exact manifest members for `linux` and `initrd.gz`. This is historical artifact authentication, **not** a freshness or upgrade check. Supplied files are never overwritten. The authenticated initramfs is streamed to check its original `/init` and debug-shell helper without extracting or executing either on the host.

## Replay the independent expectation

On x86-64 Linux, provide a C compiler, Linux KVM headers and access to actual `/dev/kvm` with in-kernel PIC/PIT, NX and at least 39 physical address bits. Use a **new** path for the raw serial capture. A missing input, unavailable hardware, unexpected output or expired deadline is an error, not a pass.

```sh
make -f src/machine/cpu/Makefile check-debian-reference \
  DEBIAN_INPUTS=/path/to/debian-inputs SERIAL_OUT=/path/to/new.serial
```

The reference builds a sparse 512 MiB RAM image from the [32-bit Linux/x86 boot protocol](https://www.kernel.org/doc/html/v6.12/arch/x86/boot.html#the-32-bit-boot-protocol) and rechecks the exact kernel/initramfs bytes it hands to the vCPU. The E820 map, GDT, boot_params, command buffer, kernel entry/workspace and top-aligned initramfs address are all pinned. One real vCPU executes the original code. COM1 is a raw 8250-style byte transport at I/O 0x3f8, IRQ4; the guest must transmit using divisor 1 and 8N1. No filesystem is mounted from the host and no disk or network device is supplied. The 48-bit linear/39-bit physical layout matches the target board. KVM has a real, broader instruction set and clock; neither its complete device model nor its wall time is an equivalence claim for Sods.

The unchanged Debian `/init` uses the [documented BOOT_DEBUG=3 option](https://www.debian.org/releases/trixie/amd64/ch05s03.en.html#installer-args) to start a first shell (`just booted`). After that shell exits, PID 1 mounts procfs and starts its second shell (`before init`). No `init=` or `rdinit=` replacement is used. On the actual second prompt, a fresh nonce ties the following observations to that run:

1. The running kernel release matches the pin, procfs reports PID 1 as `/bin/sh -e /init`, and the interactive shell has PID greater than 1.
2. A foreground child shell prints the evaluated result `17+20 = 37` and exits 37. Its waiting guest parent prints the actual status. Command echo, shell tracing and stale nonce output are not results.
3. The report records byte offsets and the digest of this particular raw capture. Nonces, PIDs and kernel timing vary. Host timestamps locate phases, not a speed guarantee. The vCPU is stopped and reaped after the status; 37 is **not** a VM shutdown code.

This is an independent input/expectation fixture. It does not by itself show Sods decompressing Linux, running PID 1, or reaching a shell. Its [separate current machine-entry witness](../../../src/machine/boot/README.md) identifies exactly what currently executes on Sods.

To check the Sods [public machine entry point](../../../src/machine/boot/README.md) with the identical tuple, run `make -f src/machine/cpu/Makefile check-debian-layout DEBIAN_INPUTS=/path/to/debian-inputs` with the normal WASM_CC and BUILD. It verifies both complete input hashes, boot parameters/E820 and six selected physical-RAM windows (kernel and initramfs start/middle/end). It deliberately executes **zero** guest instructions.
