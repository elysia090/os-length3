# Source-linked dynamic execution

The file process runs the original AMD64 PIE, its ELF interpreter and a separately linked shared object. It starts at the interpreter's entry with the main's program headers and entry in auxv. The interpreter maps the DSO, applies relocations, calls the DSO's constructor and transfers control to the main. The executable can print `dynamic-pie:42` only if its imported C function sees the constructor's result. Neither Sods nor the host substitutes a loader or library.

Select this mode explicitly: give `runMappedFiles(cpu, input)` a VFS, its mount namespace, real inherited open descriptions, path, argv/env, and `sources: {main, interpreter, libraries}`. Supply the same VFS's original executable-source capabilities and a catalogue from `captureMappedLibraries(vfs, grants)`. Even a deliberately empty catalogue must be supplied. Verify original bytes against trusted release pins before issuing these capabilities; a name, digest or equivalent bytes at another inode are not authority. An unavailable/foreign catalogue or a prepared-code selection cannot select this source-linked route. The static entry, packaged default, prepared AOT and Linux-machine execution remain distinct.

## Reproduce

On AMD64 Linux with unprivileged user/mount/network namespaces, [Landlock](https://docs.kernel.org/userspace-api/landlock.html) filesystem access rules, a native C compiler, the pinned WASI SDK, Node dependencies and Chromium installed:

```sh
make -C ricebox/sods check-granted-libraries \
  WASM_CC=/path/to/wasi-sdk/bin/clang CHROMIUM_EXECUTABLE=/path/to/chrome \
  LIBC_PROFILE=musl DYNAMIC_ROOT=/path/to/original-musl-root
```

The runner verifies all three [original SHA-256 pins](fixtures/dynamic/musl-files.sha256) before execution. These are the original local musl fixture, not binaries asserted to ship in the default Ricebox release. The checked-in programs are [main.c](fixtures/dynamic/main.c) and [library.c](fixtures/dynamic/library.c). A different build, even one with the same names, is not silently substituted.

To regenerate these exact original bytes, use the tarball from the [upstream musl 1.2.6 release](https://www.openwall.com/lists/musl/2026/03/20/1), AMD64 GCC 16.2.1 (20260810) and GNU binutils 2.47:

```sh
sh ricebox/tslinux/test/fixtures/dynamic/stage-musl.sh musl-1.2.6.tar.gz NEW_ROOT
```

Staging is offline. It verifies the source archive before unpacking, builds musl inside a disposable directory, links the unmodified C sources with the resulting compiler wrapper and checks all three output pins before creating the destination. No host loader is installed.

* **Ordinary positive:** Native Linux calls `execve` on the actual PIE in a fresh private root without a loader override or environment. Node and a dedicated Chromium Worker use those same original bytes. Their first instruction is in the original interpreter. Checked executable windows are observed for all three roles; stdout, stderr, exit status and guest open-description offsets are compared.
* **Ordinary refusals:** The native harness issues Landlock rules for exact original inodes before executing. Missing grant, wrong grant to a byte-identical different inode, and replacement with an identical new inode deny the required object. The test separately records real native open results for the canonical file and the decoy. The three routes yield identical empty stdout, loader stderr and exit 127. The precise OS check need not be the same syscall: Landlock denies the read; TSLinux denies executable use without its catalogue member. Wrong interpreter authority and non-executable main both fail with EACCES before guest entry.
* **Additional product policy:** A same-byte write makes an actual TSLinux interpreter or library inode revision stale while its real Wasm compile is pending. Node and a fresh Worker must refuse the old translation before it can execute. These artificial timing checks of a deliberate product policy are not claimed as native Linux revocation of an already mapped inode. Separate tests reject missing/foreign catalogues and prepared-code selection without starting the CPU.

The Debian/glibc fixture is a separate, strict parity run (`LIBC_PROFILE=debian`). Native Linux reaches the same output, but the current translated CPU does not advertise glibc's complete AMD64 baseline. The unmodified Debian libc reports `CPU ISA level is lower than required` and exits 127 in both guests. No feature bits, libc tunables, guest bytes or fallback paths have been changed to turn this into a success. See the [separate process-ABI witness](PROCESS-ABI.md) for signals, I/O and termination. Full scheduler/fork, prepared image reuse and a default application launch are not proven by the musl result.
