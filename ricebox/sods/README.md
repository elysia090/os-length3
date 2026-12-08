# Sods

Sods translates x86-64 instructions to WebAssembly. There are two ways in:
**translate one static Linux program**, or **boot a guest Linux kernel**. The
first produces a module; the second runs a machine. They are not fallback
paths for one another.

| Given | Start here | What to check |
| --- | --- | --- |
| A static x86-64 Linux ELF | [Translator CLI](src/main.rs) or [translator API](runtime/translate.ts) | [Run a translated program against native Linux](../tslinux/test/programs/run.sh). In kernel-less mode, [TSLinux](../tslinux/) supplies Linux services; Sods does not. |
| A release manifest and its SHA-256 | [`runLinux`](system/index.mjs) ([types](system/index.d.mts)) | [Boot Debian and run a command in its shell](system/README.md#bidirectional-serial-terminal). The guest kernel handles system calls, processes and files. |

## Translate a program

Run commands from the **repository root**. Replace `INPUT.elf` with a static
x86-64 Linux executable and choose a new output file:

```sh
cargo run --locked --release --manifest-path ricebox/sods/Cargo.toml -- INPUT.elf OUTPUT.wasm
```

The default translates the code discovered from the program's entry points.
Add `--whole` before the input to request whole-image discovery.
Writing `OUTPUT.wasm` does not verify the program ran. To follow the
implementation, start at the [ELF reader](src/elf.rs), then [code
discovery](src/find.rs) and [module emission](src/image.rs). The
[translated-program ABI](src/abi.rs) is distinct from the [system
machine's ABI](system/machine/machine-abi/).

The [private npm package](package/npm.ts) exposes `sods/translate`,
`sods/host`, and `sods/targets`. The caller supplies the translator
Wasm; the package does not bundle a kernel or launch a guest. The
[host adapter](runtime/host.ts) supplies platform facilities.

### Reproduce the opcode table

The [scanner](src/scan.rs) reads a [checked-in table](src/scan_table.rs)
built by the [table generator](examples/scan_table.rs). Generate a candidate
outside the source tree first: redirecting into the checked-in table would
truncate a compiler input *before* Cargo builds the generator.

```sh
table=$(mktemp)
cargo run --locked --release --manifest-path ricebox/sods/Cargo.toml --example scan_table \
  > "$table" && cmp "$table" ricebox/sods/src/scan_table.rs
```

A clean checkout should compare equal. If the decoder changed, inspect the
diff before replacing the checked-in table.

## Runtime tests

Use Node 24 and npm for the npm package build/test. From the repository root:

```sh
cargo test --locked --manifest-path ricebox/sods/Cargo.toml
node --test ricebox/sods/test/runtime/targets.test.ts ricebox/sods/package/npm.test.ts
make -C ricebox/sods/system/machine/vm check
```

These check the translator, public package and target registry, and machine
I/O respectively. None is a Linux boot. For kernel-less tests that need
BusyBox, use the [fixture staging tool](../distribution/verification/test/fixtures/stage-sods-userland.ts)
on the checked local release Web root, then follow the [TSLinux test
instructions](../tslinux/README.md#entry-and-verification):

```sh
node ricebox/distribution/verification/test/fixtures/stage-sods-userland.ts WEB_ROOT NEW_FIXTURE_DIR
```

For a guest kernel, use the [system reproduction instructions](system/);
they distinguish a kernel log from a shell that actually accepts input.

To see which *translator* input and host combinations have evidence, query
the [target registry](runtime/targets.ts) rather than inferring support from
Wasm portability:

```sh
node ricebox/sods/runtime/targets.ts
node ricebox/sods/runtime/targets.ts --one
```

The first command separates verified, unverified, unimplemented and
excluded combinations and names the evidence for verified ones. The second
reports container/terminal implementation ownership, not machine coverage.
[Distribution](../distribution/) selects the launch mode; [Muk](../muk/)
owns OCI setup.
