# Unmodified Debian installer on Sods

The target is the [pinned Debian 13.8 amd64 installer](pin.json) with its
original kernel, initramfs and `/init`. This diskless target needs no ISO,
disk driver, NIC, graphical desktop or systemd. It tests full-system
execution through two interactive shells. An installed system would be a
separate target with persistent storage and a different boot contract.

## What the test measures

The [probe](probe.mjs) calls public `startMachine` with the authenticated
bytes. It uses the same `run`, `work`, `context` and `compilePending` as
a process launch. The loader prepares memory once. The guest owns all
later changes to CR3, page tables, handlers, kernel memory and the UART.
There is no host decompressor, console script or process service in Sods.
See [execution ownership](../../src/ownership.md).

The default test stops at 2,500,000 work units. Longer grants add checks
on data actually written by the guest. A successful diagnostic only
proves the selected prefix. Work counts include partial REP, delivered
faults, interrupt entry and elapsed idle time. Retired counts exclude
those costs until an instruction completes.

| Budget in work units | Required observation for these inputs |
|---:|---|
| 0 | Protected entry at `0x01000000`, ESI at `0x9000`, GDT, E820, command line, sampled payload and initrd bytes |
| 1 | First `CLD` advances EIP by one |
| 51 and 52 | The first `CPUID` executes and advances EIP by two |
| 18,626 and 18,627 | Last protected instruction and 64-bit entry at `0x01000200`. A second launch using an unsplit grant has the same CPU state |
| 2,500,000 | Execution continues in the relocated decompressor |
| 845,000,000 | Original Linux version and command line, UART boot console and CPUID-derived TSC frequency |
| 1,010,000,000 | Guest ttyS0 console and FXSAVE selection |
| 1,100,000,000 | Guest devtmpfs initialization |
| 1,400,000,000 | The kernel has announced unpacking the root filesystem |
| 1,800,000,000 | The guest has switched its clock source to the TSC |

These budgets, hashes, addresses and strings are fixture assertions. They
are absent from the execution engine. A stop before the requested grant
returns a nonzero status and records PC, GPRs and any readable instruction
bytes. `booted` remains false because this bounded probe does not run the
interactive /init witness.

## Board and scope

- The loader follows the [protected boot protocol](https://docs.kernel.org/arch/x86/boot.html#the-32-bit-boot-protocol).
  The installer gets 512 MiB of sparse physical RAM and a single CPU.
  The original payload starts at file offset 20,480. The original initrd is
  loaded at physical address 496,107,520. The SDK accepts at most 128 MiB
  of combined inputs and 2 MiB to 1 GiB of page-aligned RAM.
- The CPU implements flat protected entry, four-level long-mode translation,
  GDT, IDT, a TSS, interrupt gates, ring changes and a subset of x86-64.
  CPUID describes a target CPU. Some advertised families remain partial,
  including x87, MMX and SIMD. FXSAVE and FXRSTOR preserve empty and
  flat MMX state. Other nonempty x87 stacks remain unsupported.
  UD2 raises #UD at the faulting PC. Unimplemented instructions stop. Absent MSRs raise
  `#GP` via the guest IDT. Compatibility mode, five-level paging and nested
  exception handling are incomplete.
- One unit advances the virtual TSC by one. The PIT ticks once per 256
  units. CPUID 0x15 reports 305,454,592 Hz. The RTC starts at 2000-01-01 UTC. PIC, PIT, RTC and COM1 cover
  the exercised register and interrupt subsets. The ISA bus returns all
  ones for unclaimed reads. The PCI bus has no installed functions.
  Unsupported operations on implemented devices stop. The fixture has
  no APIC, disk or network device.
- The kernel's `Run /init as init process` line records an attempt.
  The first exact debug-shell line comes from the original script.
  The second prompt follows the mounts and device initialization.
  The observer then reads the actual PID 1 argument vector through
  procfs and checks the child shell and its exit status.

## What the run exercises

The kernel and ordinary processes share [the scalar executor](../../src/execution/interpreter.rs).
Segment checks read a selector with the caller's privileges and consult
the GDT as supervisor. VERR and VERW only publish ZF after a successful
operand access. The guest CPU advertises the x86-64 baseline including
MMX. Packed addition, unsigned byte minimum and maximum use the same
[integer lanes](../../src/cpu/packed.rs) for MMX and XMM.
The [instruction index](../../src/ownership.md#instruction-fetch) grows
on demand as the kernel decompresses the archive and crosses address
windows during exec and system calls.

## Reproduce

Run from `ricebox/sods` using Python 3.11+, GnuPG with `gpgv` and the
[normal build tools](../../README.md). The explicit download is about
53 MB. Later commands use local inputs. No images or keys are shipped.

```sh
inputs="$(mktemp -d)"
python3 test/debian/verify.py "$inputs" --fetch
make diagnose-debian DEBIAN_INPUTS="$inputs"

# Longer optional run, with checkpoints on stderr and a JSON report on stdout.
SODS_BOOT_PROGRESS=1 SODS_BOOT_UNITS=1800000000 \
  node test/debian/probe.mjs "$inputs" > boot.json
```

The [verifier](verify.py) authenticates all three historical Debian
signatures, the checksum manifest and both boot images. It checks the
setup header, the original init and debug helper, and the shell's ELF
interpreter without executing guest files on the host. The [probe](probe.mjs)
rechecks both image hashes over its owned bytes. Supply a larger
`SODS_BOOT_UNITS` to continue past the last documented checkpoint. The
serial string and its SHA-256 digest are included in the report.

## One serial acceptance test

Use a fresh capture path for each run. The observer drives the same
two-prompt exchange on either target. `--sods` starts the SDK probe in
stdio mode, where only UART bytes reach stdout. Host input waits while
the UART is full. A receive IRQ can wake an interruptible HLT. The
observer fails on an early stop, exhausted budget or timeout. No failure
changes engines. The Sods defaults are 50 billion units and two hours.
Both limits are configurable. The observer alone reports success. A
budget-only probe keeps `booted` false even if it has printed guest text.

```sh
capture="$(mktemp -d)"
SODS_BOOT_TRACE="$capture/work.jsonl" make check-debian \
  DEBIAN_INPUTS="$inputs" DEBIAN_SERIAL="$capture/sods.serial"
```

To select a timeout or save a clean JSON result, use the observer directly
after `make compiler`. The optional trace appends one JSON record when a
grant crosses a 20-million-unit boundary, emits serial data, ends at a
checkpoint or stops. Use fresh paths for each run. The work counter marks
the end of the grant containing a byte. It is an upper bound on when that
byte was emitted. Host timing depends on machine load.

```sh
capture="$(mktemp -d)"
SODS_BOOT_TRACE="$capture/work.jsonl" python3 test/debian/reference.py \
  "$inputs" "$capture/sods.serial" --sods --timeout 7200 > "$capture/result.json"
```

For an independent positive control, put `qemu-system-x86_64` on PATH.
QEMU TCG uses its own board and loader. It cannot establish Sods
execution, physical layout or performance.

```sh
python3 test/debian/reference.py "$inputs" "$inputs/reference.serial"
```

The [observer](reference.py) uses one CPU, 512 MiB, no disk or network,
and the exact command line including `BOOT_DEBUG=3`. It waits for the
first debug prompt, exits that shell, then waits for the second after
procfs setup. A fresh nonce identifies complete output lines reporting
`/bin/sh -e /init`, shell PID greater than one, the pinned release,
`17+20=37` and child exit 37. The parent reports the status. The selected engine is
stopped after the status. Echoed commands cannot pass these checks.

The manifest, authentication and serial checks derive from the repository's
[earlier fixture at 19704dfd](https://github.com/elysia090/os-length3/tree/19704dfdc19f414476c1a7536b19df43d053082b/ricebox/sods/test/machine/debian).
The current reference uses QEMU TCG. It does not require KVM.

## Direct boot

The same serial observer can boot a smaller custom kernel and the
original installer userspace. It still waits for both debug prompts,
checks PID 1 and the child status, then requires a read-only EROFS
root in /proc/mounts. The original `check-debian` test stays independent.

The [kernel script](direct/kernel.sh) uses an unmodified Linux 6.12.117
tree, tinyconfig, built-in drivers, one UART and a 100 Hz tick. It leaves
printk enabled for diagnostics. There is no PCI, ACPI, SMP, module loader,
KASLR or initrd support. Use a trusted kernel build. Its local SHA-256
in boot.json identifies that build. Debian signs the source installer
inputs. The local kernel has no Debian signature.

Run the original input verification above first. Building requires GNU
make, a native x86-64 compiler, binutils, bc, flex, bison and development
headers for ELF and OpenSSL. The pinned image uses bsdtar (libarchive
3.7.4) and mkfs.erofs (erofs-utils 1.8.6). Tool versions can change the
derived filesystem bytes. Preparation fails on any hash mismatch.

```sh
sods="$PWD"
work="$(mktemp -d)"
curl -fsSL https://deb.debian.org/debian/pool/main/l/linux/linux_6.12.117.orig.tar.xz -o "$work/linux.tar.xz"
echo "77cf7a48a73aeaa7cf4f94cb6d17f8fe545bf33a5dd8a56d6428db3a54645c74  $work/linux.tar.xz" | sha256sum -c -
tar -xf "$work/linux.tar.xz" -C "$work"
(cd "$work/linux-6.12.117" && KBUILD_OUTPUT="$work/kernel" sh "$sods/test/debian/direct/kernel.sh")
python3 test/debian/prepare.py "$inputs" "$work/kernel/vmlinux" "$work/boot"
make check-debian-direct DEBIAN_INPUTS="$work/boot" DEBIAN_SERIAL="$work/direct.serial"
```

[Preparation](prepare.py) converts the authenticated cpio archive to an
uncompressed EROFS image once. The host creates no guest device nodes.
The [loader](../../src/machine/boot.rs) maps static ELF64 PT_LOAD segments
at increasing physical addresses, leaves BSS zero, sets up identity paging
and enters startup_64 with RSI pointing to boot_params. A fresh 32-byte
SETUP_RNG_SEED is supplied by the probe. Linux maps the separate 71,737,344
byte image above usable RAM using phram and mtdblock. The command line
names the root. No host calls are needed for block reads. Total physical
memory is at most 1 GiB including the extra image. The default 64 MiB of
usable RAM excludes it. The installer kernel modules cannot be loaded by
this custom kernel.

### After the second prompt

Use 128 MiB of usable RAM for the 64 MiB tmpfs write. The check requires
GNU as and ld on the host. It runs in a fresh guest with no persistent disk.

```sh
python3 test/debian/prepare.py "$inputs" "$work/kernel/vmlinux" "$work/live" --ram 128
python3 test/debian/reference.py "$work/live" "$work/live.serial" --direct --exercise > "$work/live.json"
```

The original installer can run the same checks with `--sods --exercise`
and the original input directory. Only the raw phram read requires the
direct image.

The [exercise](exercise.py) records wall time between complete UART
markers and guest uptime at 10 ms resolution. These are end-to-end command
times, including scheduling and console delivery. Short intervals can
share a grant. The clock advances over idle time, so guest sleep is
independent of elapsed host time. The installer shell starts on
/dev/console without job control. A [small test program](guest-check.S)
in /run gives a foreground shell its own controlling ttyS0 for Ctrl+C.
It also checks that a null read kills only its process. The remaining
checks exercise dmesg, 200 external commands, a pipe, the root device,
tmpfs and a nonzero sync/readback. The separate wc pass scans the
file again. These timings do not measure persistent storage, SMP, network
throughput or a self-hosted build.
