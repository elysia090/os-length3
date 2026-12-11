# Static process image: compare Linux before the first instruction

Run `make check-process-image WASM_CC=/path/to/wasi-sdk/bin/clang JQ_ELF=/path/to/original/jq CHROMIUM_EXECUTABLE=/path/to/chrome` in `ricebox/sods` on AMD64 Linux with GNU binutils, a C compiler, Python 3 and GDB. The test never substitutes another jq.

The explicitly selected, source-linked file process accepts AMD64 static ET_EXEC at its original fixed addresses (above the 64-KiB floor) and self-relocating ET_DYN marked DF_1_PIE. Both must fit the existing 256-MiB mapped process limit, with readable segment headers and a file-backed RX entry. A fixed image with a dynamic table, or a static PIE requiring external objects, refuses. This is not an interpreter grant or a full Linux ABI.

The test runs a fixed-address program linked at 2 MiB and the pinned, unchanged jq (SHA-256 `457848aca4c3278e5bbe83f979c8c735e7fac45b4291bc93c75c0579f24b46cf`). GDB samples only the native process it starts. The same files and arguments execute in a Node process and a new dedicated Chromium Worker. The following values must match:

* ELF-relative entry, every file-backed byte of each PT_LOAD, actual access at page boundaries and the tail, and the whole memory tail beyond the file bytes. The oracle reads actual page-run permissions and tail bytes, not permissions predicted from the segment flags.
* The actual 16-byte stack alignment, complete argument/environment vectors and pointers to readable 16-byte entropy and exec name. Comparable auxv entries are PHDR, PHENT, PHNUM, PAGESZ, BASE, ENTRY, UID/EUID/GID/EGID and SECURE. Random bytes and ASLR addresses are not expected to be identical. Other machine-specific auxv entries are not being claimed.
* All 1,264 ELF RELATIVE targets in the original jq after its own startup code relocates them, before ARCH_SET_FS. The test reads the resulting pointer minus load bias, compares it with each ELF addend, and hashes all target/value pairs in file order. No host relocation is applied.
* Real stdout/stderr and full exit status. A non-ELF and a genuine unlinked AMD64 object both fail with ENOEXEC on Linux, Node and Worker.

Two additional ordinary GNU-linked programs, one fixed ET_EXEC and one static PIE, each carry a read-only file segment with an eight-byte marker and 8,200-byte tail, plus an independent read-only pure BSS. The last file page really stays read-only; nonzero trailing bytes in the executable file are visible there. The following anonymous pages and the entire pure BSS are read/write on AMD64 Linux. The suite compares their full bytes and per-page permissions on all three routes. See Linux [elf_load](https://github.com/torvalds/linux/blob/v6.17/fs/binfmt_elf.c#L372-L415), [do_brk_flags](https://github.com/torvalds/linux/blob/v6.17/mm/vma.c#L2589-L2599), and [the x86 data flags](https://github.com/torvalds/linux/blob/v6.17/arch/x86/include/asm/page_types.h#L26): partial writable file pages are padded; attempts to clear read-only file pages need not succeed. Anonymous BSS is allocated with data permissions. This profile refuses executable tails that extend beyond the exact file-backed RX bytes; it never installs anonymous writable/executable memory.

A second fixed executable moves only the empty pure-BSS file offset beyond EOF; Linux and the two guests still agree. Conversely, a valid binary linked at 384 MiB runs natively but is explicitly refused with ENOMEM by the bounded process profile rather than being silently relocated.

The fixed witness has no guest dynamic linker. Shared libraries, signal delivery and prepared image reuse are separate contracts.

Cross-process module reuse and real same-PC mapping replacement are checked in the separate [executable lifetime gate](EXECUTABLE-LIFETIME.md).
