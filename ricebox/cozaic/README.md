# Cozaic

Cozaic is a C object compiler for **Linux x86-64 musl**. Its native CLI
and import-free WebAssembly module share the preprocessing and compilation
core. Both emit little-endian x86-64 ELF relocatable objects (`ET_REL`).
WebAssembly is a way to host the compiler, not its output format.

The supported target is selected with `--target=x86_64-linux-musl`.
See [C17 coverage](docs/c17-coverage.md) for the tested language and ABI
surface. Cozaic does not claim full C17 conformance.

## Build and check

On x86-64 Linux, from the repository root, with a C11 compiler, Clang
with a wasm32 backend, `wasm-ld`, Python 3 and GNU binutils:

```sh
out=$(mktemp -d)
sh ricebox/cozaic/build.sh "$out/bin"
python3 ricebox/cozaic/test/preprocess/file-index.py --compiler "$out/bin/cozaic"
```

The check compiles and links a hosted C translation unit with a local
C toolchain, checks the resulting dependency list, and verifies that
a rejected input leaves the previous object and dependency file intact.
It needs neither Chrome nor an external sysroot.

The build writes `cozaic`, `cozaic.wasm` and `cozaic-atomics.o`. Set
`CC` for the native build and `WASM_CLANG`/`WASM_LD` (or `WASI_SDK`) for
the Wasm toolchain. The default profile is compact. The opt-in
`COZAIC_NATIVE_PROFILE=wide` and `large` builds raise native capacity;
the Wasm module stays compact.

## What the compiler owns

- The CLI compiles one source with `-c` or preprocesses it with
  `-E -P`. `-o` selects the object path. `-MD` and `-MMD` add a Make
  dependency file. Hosted include paths and the sysroot are relative
  to the project root.
- The Wasm host supplies file bytes. Successful compilation returns an
  ELF object for a Linux linker, not a program the browser can execute
  directly.
- Neither compile entry calls another compiler or an assembler.
  Linking and archiving are separate operations; the native driver
  can invoke explicitly supplied GNU tools. The caller provides libc,
  startup objects and any required runtime libraries.

## Where to read next

| Question | Entry point |
| --- | --- |
| How do source bytes become an ELF object? | [Design and source map](docs/design.md) |
| Which operations and limits are verified? | [C17 coverage and target contract](docs/c17-coverage.md) |
| How do I rerun the native, Worker, or performance checks? | [Reproduction guide](docs/reproduce.md) |
| Why is it correct to leave work out of the generated code? | [Scoped work bounds](LOWER-BOUND.md) |
| How fast is the generated code? | [Measured programs](test/perf/generated-code.md) |
