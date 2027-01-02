# Original distribution workloads

## Unmodified shell replay

The separate `stock-check` target requires the named original distribution inputs;
missing or changed inputs fail rather than skip or substitute a host shell:

```
SODS_BASH_ELF=/path/to/bash SODS_BUSYBOX_ELF=/path/to/busybox \
SODS_INPUT_GRANTS=/path/to/grants.json make -C /path/to/sods stock-check
```

The hashes are pinned in [stock.test.mjs](runtime/stock.test.mjs). Each actual native binary and the
Wasm engine receive the same empty environment and new nonce command. The command
writes stdout, temporarily redirects to stderr, restores stdout, then exits 37.
The second run reloads a new owner in the same resident module. This target is
Node acceptance, not browser Worker, complete syscall coverage or Debian boot.

## Authentic namespace replay

Use the original published [Linux 0.6.5 archive](https://github.com/elysia090/os-length3/releases/download/os-length3-linux-v0.6.5/os-length3-linux-0.6.5-x86_64-ec84d6a4f34359f322726e323e294b03987a19b1aa544563c846ca1a83060ee3.tar.zst)
without modifying its contents. The offline input preparation verifies the whole
archive, the Bash/BusyBox/passwd member digests and modes, and the immediate `/usr`
children before declaring that directory complete. It writes only those three
input files and their fixed guest namespace; it never reads host `/etc/passwd`.
Python 3.11+, zstd, GNU as/ld, Node and native x86-64 Linux are required for this
optional artifact test, not for product execution.

```sh
python3 test/runtime/prepare-inputs.py /path/to/archive.tar.zst /new/input-directory
SODS_INPUT_GRANTS=/new/input-directory/grants.json \
SODS_BUSYBOX_ELF=/new/input-directory/busybox make namespace-check
```

The test creates its native input files beneath a private temporary directory,
then compares exact mode, size, all 74 passwd bytes, EOF and exit 37 with two fresh
Wasm owners. The original BusyBox also reads that same declared file with `cat`,
matching native bytes and exit 0. It also requires unprovided and incomplete names
to refuse explicitly.
`make check` separately covers ordinary native file offsets, shared duplicates,
per-owner isolation, all original path/error assertions, UTF-8 byte limits, and
standalone admission boundaries. A Node pass is not a browser pass.

## Run the original packaged shells

The optional shell gate needs the original Ricebox 0.0.1 `payload/guest`
index and packs, Python 3.12+, zstd, Node and Chromium on Linux/x86-64.
The native oracle needs permission to create private user, mount and PID
namespaces. It does not change the host root or give host paths to the guest.

```sh
make shell-check GUEST=/path/to/Ricebox/payload/guest CHROMIUM=/usr/bin/chromium
```

The gate verifies the original index, compressed packs and exact Bash/BusyBox
members before running them. BusyBox receives an empty namespace; Bash receives
only the authenticated directory metadata and passwd bytes. Both execute the
same fresh-argument command with empty environment: stdout, redirected stderr,
restored stdout and exit 37. Native output is compared per stream; Node and the
real dedicated Chromium Worker also check the stream order.

The unchanged package driver checks source consumers and, in a second run,
the Worker code from a fresh offline npm installation. A separate Node witness
imports that installed package and checks two fresh owners per Image. The
compiler and every shipped module must match the built artifact. The public
entry and its relative JS bridge modules are all in `src/`; there is no
browser-only bundle, alternate runtime or checkout fallback for installed
execution. Only named `.mjs`/`.d.mts` modules are staged into the npm package,
not Rust sources or private test evidence.

The final native timeout check kills its owned harness child and observes the
namespace leader's pidfd and closed output. This checks the native oracle's
cleanup, not browser UI Stop, SIGINT handling, an interactive terminal, dynamic
linking or Linux boot. The browser cases retain their 12-second Worker and
18-second outer deadlines. A documented filter/missing-browser negative control
must fail rather than silently skip the package witness.
