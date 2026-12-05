# Cozaic verification

Run the commands from the repository root. Suites are grouped by the primary
contract they check:

| Path | Contract |
| --- | --- |
| [cli/](cli/) | Native driver options, diagnostics and Make dependency sidecars. |
| [preprocess/](preprocess/) | Source phases, directives, include roots, macro expansion and physical locations. |
| [language/](language/) | C types, expressions, objects and their emitted machine code. |
| [abi/](abi/) | Mixed GCC/Cozaic ELF linking, relocation, SysV calls, stack and data. |
| [browser/](browser/) | The raw compiler and preprocessing pipeline in real Chrome Workers. |
| [fixtures/](fixtures/) | Shared source tree and native drivers. Guest-visible fixture names are unchanged. |
| [perf/](perf/) | Reproducible native/Worker comparisons, including historical baselines. |

The browser runners are test hosts, not a separate shipped compiler or a
production dependency. They consume the same COZAIC_WASM output as the other
test suites.

Multi-word host-side filenames use hyphens. Fixture paths, Make target
names, diagnostic coordinates and Worker URLs are test inputs, not host
naming examples; do not rename them as part of a filename cleanup.

## Run the local and Worker oracles

For the C2 exit gate, set `c2_before` to the Cozaic binary from
`bb73ad6b` and `reference_root` to the pinned GCC 16.2/Make 4.4.1
sysroot. Pass the generated results directory to the header Worker
runner with `CPP_ORACLE_ARTIFACTS`. Earlier feature-slice tests
that assert the old preprocessing refusal boundaries use their
corresponding historical binaries.

Use `c3_before` for the binary from `ac84bf99` when running the C3
integer tests. The Worker runner accepts their manifest through
`INTEGER_ORACLE_ARTIFACTS`. Earlier integer-slice tests that assert
historical refusal boundaries use the binary from the corresponding
slice.

The C4 oracle takes the same pinned GCC reference root. Set
`ORDINARY_MEMORY_ARTIFACTS="$out/ordinary-memory"` when running the Chrome Worker gate.

```sh
python3 ricebox/cozaic/test/language/ordinary-memory.py \
  --compiler "$out/bin/cozaic" --reference-root "$reference_root" \
  --results "$out/ordinary-memory"
```

The C5 oracle uses the same reference root. Set
`OBJECT_EXECUTION_ARTIFACTS="$out/object-execution"` for Worker replay.

```sh
python3 ricebox/cozaic/test/language/object-execution.py \
  --compiler "$out/bin/cozaic" --reference-root "$reference_root" \
  --results "$out/object-execution"
```

The System V ABI gate rotates pinned GCC and Cozaic definitions and
callers, checks assembly witnesses, and executes the linked outputs
with the selected CRT and musl 1.2.6 loader. The loader path is
supplied separately from the unpacked toolchain root.

```sh
python3 ricebox/cozaic/test/abi/sysv-calls.py \
  --compiler "$out/bin/cozaic" --reference-root "$reference_root" \
  --loader "$reference_loader" --results "$out/sysv-calls"
```

Pass `SYSV_CALL_ARTIFACTS="$out/sysv-calls"` to the Chrome compile
pipeline to compare the Worker objects and run the same link plans
with its output.

The ordinary zero-fill gate checks virtual `SHT_NOBITS` layout and alignment,
relocations to `.bss`, and typed symbol binding using ELF inspection and an
independently compiled GCC driver. The 32-bit layout edge is inspected in
ET_REL but not linked. The Wasm replay checks exact outputs, diagnostics and
old owned bytes on a single import-free compiler instance.

```sh
python3 ricebox/cozaic/test/abi/zero-fill.py \
  --compiler "$out/bin/cozaic" --results "$out/zero-fill"
node ricebox/cozaic/test/abi/zero-fill-wasm.cjs "$out/bin/cozaic.wasm" "$out/zero-fill"
```

Pass `ZERO_FILL_ARTIFACTS="$out/zero-fill"` to the Chrome compile pipeline
to replay the same ELF objects, diagnostics and old owned bytes in a Worker.

The call-arity gate compiles generated definitions and call sites through
127 arguments, links GCC and Cozaic in both directions, and verifies
out-of-limit diagnostics without replacing the previous object or depfile.

```sh
python3 ricebox/cozaic/test/abi/call-arity.py \
  --compiler "$out/bin/cozaic" --results "$out/call-arity"
```

Pass the generated `*-caller.c` and `*-definition.c` files to
`chrome-elf-abi.cjs`, then pass its output via `--objects` to run
the same mixed-object checks with the Worker artifacts.

The macro-arity gate checks GCC token parity for dense and sparse
replacements through 127 named arguments, including all three use
kinds, variadic tails and plan lifetimes across `#undef`. Set
`MACRO_ARITY_ARTIFACTS="$out/macro-arity"` for Worker replay.

```sh
python3 ricebox/cozaic/test/preprocess/macro-arity.py \
  --compiler "$out/bin/cozaic" --results "$out/macro-arity"
```

The plan capacity gate checks live admission, exact fits, coalescing and
splitting, unavoidable packing, and the same diagnostics and retained
outputs after a rejected definition. It also exports replay inputs for
checking that a fresh hosted request restores the immutable target plans.

```sh
python3 ricebox/cozaic/test/preprocess/plan-capacity.py \
  --compiler "$out/bin/cozaic" --results "$out/plan-capacity"
```

The block binding gate checks the C17 value of 511 block identifiers,
including 127 live formal parameters, and exercises nested shadowing
and same-Worker recovery after a failed body. Set
`LOCAL_BINDING_ARTIFACTS` for Worker replay.

```sh
python3 ricebox/cozaic/test/language/local-binding-limit.py \
  --compiler "$out/bin/cozaic" --results "$out/local-bindings"
```

The enum-capacity gate checks 1,023 file-scope enumerators against GCC,
including signed values, bucket wraparound and Worker reuse after rejection.
Set `ENUMERATION_CAPACITY_ARTIFACTS` for Worker replay.

```sh
python3 ricebox/cozaic/test/language/enumeration-capacity.py \
  --compiler "$out/bin/cozaic" --results "$out/enumeration-capacity"
```

The declarator gate compares nested groups, pointer/array/function
precedence, VLA formals and abstract declarations with GCC.
Set `DECLARATOR_DEPTH_ARTIFACTS` for Worker replay.

```sh
python3 ricebox/cozaic/test/language/declarator-depth.py \
  --compiler "$out/bin/cozaic" --results "$out/declarator-depth"
```

The block-depth gate checks 127 lexical scopes, deep loop control,
initializers that do not count as blocks, and VLA scope exit via `goto`.
Set `BLOCK_DEPTH_ARTIFACTS` for Worker replay.

```sh
python3 ricebox/cozaic/test/language/block-depth.py \
  --compiler "$out/bin/cozaic" --results "$out/block-depth"
```

The anonymous-record oracle compares qualifiers and alignment before
and after an untagged member. Tagged members still require a name;
promoted const members remain unwritable. Set `ANONYMOUS_RECORD_ARTIFACTS` for Worker replay.

```sh
python3 ricebox/cozaic/test/language/anonymous-records.py \
  --compiler "$out/bin/cozaic" --results "$out/anonymous-records"
```

### Hosted release closure

`hosted-release.py` verifies the Distribution zlib archive's SHA-256,
uses the release's `configure` with pinned GCC, and builds its stock
Make compile and archive targets with Cozaic. The GCC-generated
`zconf.h` supplies the system header configuration. The test runs
the release's static and 64-bit `make test` programs, audits a no-op
and an `inflate.h` rebuild, and checks an explicit versioned shared
link and PIE clients against the pinned loader. The independent
inih r62 unit test exercises the upstream INI inputs and compares
stdout with the release baseline. [zlib release](https://github.com/madler/zlib/releases/tag/v1.4), [inih release](https://github.com/benhoyt/inih/releases/tag/r62)

```sh
python3 ricebox/cozaic/test/abi/hosted-release.py \
  --compiler "$out/bin/cozaic" --reference-root "$reference_root" \
  --loader "$reference_loader" --zlib-archive /path/to/zlib-1.4.tar.xz \
  --inih-archive /path/to/inih-r62.tar.gz --results "$out/hosted-release"
```

Set `HOSTED_RELEASE_ARTIFACTS="$out/hosted-release"` for the Chrome
compile pipeline. The Worker receives the same source and header
bytes and must return matching dependencies and ELF bytes. The
pipeline archives and links the Worker objects, runs both zlib
clients and the inih verifier, and compares their output.

Distribution supplies the pinned sysroot, CRT and libraries. The
selected runtime only executes linked artifacts.

### General hosted C17 compatibility audit

The x86-64 musl audit uses pinned GCC 16.2.0 with
`-std=c17 -pedantic-errors`. The combined translation-limit program
exercises all 22 limits together, including 4,095 external identifiers,
4,095 simultaneously defined user macros, and 63 nested record definitions.
Both compilers translate, statically link, and execute the program.
The Chrome Worker produces the same Cozaic object and dependency list.
[WG14 C17 translation limits](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n2310.pdf#page=33)

| Area | Verification |
| --- | --- |
| Source and preprocessing | Equivalent UTF-8 and universal character identifiers link across GCC and Cozaic objects. Direct and expanded pragmas, character constants in `#if`, physical source locations and diagnostic payloads run through the preprocessor regression. |
| Function definitions | The ABI gate exercises identifier lists, VLA and function parameters, promoted narrow integers and floats in registers and on the stack, prototype checks, and parameter-scope tags and enumerators. A Unicode function checks the lifetime and encoding of `__func__` across GCC and Cozaic objects. |
| Complex and type-generic math | The numeric gate passes all three complex types between GCC and Cozaic, including variadic arguments, mixed record lanes, static initializers and full-range division. It checks type selection, single evaluation, and floating-point rounding and exception flags. |
| Atomics and hosted headers | The same gate compiles and runs a TU including all 29 standard headers. Threads exercise scalar updates, fences, exchange and compare-exchange. A GCC worker and a Cozaic worker concurrently update the same aggregate through the generic runtime ABI. |

Run the combined program and numeric facilities with the built CLI and
the pinned target toolchain root.

```sh
python3 ricebox/cozaic/test/language/translation-limits.py \
  --compiler "$out/bin/cozaic" --reference-root "$reference_root" \
  --results "$out/translation-limits"
python3 ricebox/cozaic/test/abi/numeric-facilities.py \
  --compiler "$out/bin/cozaic" --reference-root "$reference_root" \
  --results "$out/numeric-facilities"
```

Set `TRANSLATION_LIMIT_ARTIFACTS` and `NUMERIC_FACILITY_ARTIFACTS` to
those result directories for `ricebox/cozaic/test/browser/chrome-compile-pipeline.cjs`.
The Worker checks object bytes, source dependencies and rejection
locations. It also relinks and executes the numeric objects it produces.

### Local test commands

On x86-64 Linux with a C11 compiler and GNU Make/binutils, build to a
separate output directory. Clang with the wasm32 target and wasm-ld also
build the import-free browser compiler. These are build and reference
test tools; neither compiler artifact invokes a system compiler.

```sh
out="$(mktemp -d)"
WASI_SDK=/path/to/wasi-sdk sh ricebox/cozaic/build.sh "$out/bin"
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/run.py \
  --cozaic "$out/bin/cozaic" --header --report "$out/abi"
python3 ricebox/cozaic/test/cli/cli.test.py --core ricebox/cozaic/src/compiler/c-to-elf.c
sh ricebox/cozaic/test/abi/stack/run.sh "$out/bin/cozaic"
sh ricebox/cozaic/test/abi/pair/run.sh "$out/bin/cozaic"
python3 ricebox/cozaic/test/abi/data/run.py --compiler "$out/bin/cozaic"
COZAIC_WASM="$out/bin/cozaic.wasm" COZAIC_CLI="$out/bin/cozaic" OUT_DIR="$out/chrome" \
  node ricebox/cozaic/test/browser/chrome-elf-abi.cjs ricebox/cozaic/test/abi/fixture/core.c \
  ricebox/cozaic/test/abi/fixture/peer.c ricebox/cozaic/test/abi/stack/stack.c \
  ricebox/cozaic/test/abi/data/consume.c ricebox/cozaic/test/abi/data/define.c \
  ricebox/cozaic/test/abi/pair/aggregate.c
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/link-objects.py \
  --objects "$out/chrome" --report "$out/browser-abi"
sh ricebox/cozaic/test/abi/stack/run.sh "$out/chrome/stack.o"
sh ricebox/cozaic/test/abi/pair/run.sh "$out/chrome/aggregate.o"
python3 ricebox/cozaic/test/abi/data/run.py --objects "$out/chrome"
python3 ricebox/cozaic/test/cli/make-dependency-rebuilds.py \
  --compiler "$out/bin/cozaic" --results "$out/headers-native"
python3 ricebox/cozaic/test/cli/compile-defines.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root
python3 ricebox/cozaic/test/preprocess/file-index.py --compiler "$out/bin/cozaic"
python3 ricebox/cozaic/test/preprocess/include-options.py --compiler "$out/bin/cozaic"
python3 ricebox/cozaic/test/cli/dep-target.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root
python3 ricebox/cozaic/test/preprocess/literal-file.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --elf-results "$out/elf"
python3 ricebox/cozaic/test/preprocess/undef.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --errno-results "$out/errno"
python3 ricebox/cozaic/test/preprocess/include-guards.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/compat"
python3 ricebox/cozaic/test/preprocess/conditions.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root
python3 ricebox/cozaic/test/preprocess/conditional-joins.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-join/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/conditional-joins"
python3 ricebox/cozaic/test/preprocess/include-roots.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-include-root/cozaic \
  --tail-baseline /path/to/pre-include-tail/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/include-roots"
python3 ricebox/cozaic/test/preprocess/word-preprocess.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-word-pp/cozaic \
  --long-baseline /path/to/pre-source-long/cozaic \
  --ll-baseline /path/to/pre-limits/cozaic --tokenizer /path/to/clang \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/source-numbers"
python3 ricebox/cozaic/test/preprocess/grouped-objects.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-borrowed-groups/cozaic \
  --limits-baseline /path/to/pre-limits/cozaic \
  --format-baseline /path/to/pre-quoted-tails/cozaic \
  --tokenizer /path/to/clang --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/source-groups"
python3 ricebox/cozaic/test/preprocess/macro-regression.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --header /path/to/unpacked/ricebox/root/usr/include/linux/iso_fs.h \
  --ftp-results "$out/ftp" --cpio-results "$out/cpio"
python3 ricebox/cozaic/test/preprocess/macro-splices.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --formal-baseline /path/to/pre-formals/cozaic \
  --body-baseline /path/to/pre-body-reference/cozaic \
  --results "$out/macro-splices"
python3 ricebox/cozaic/test/preprocess/phase2.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-phase2/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/phase2"
python3 ricebox/cozaic/test/preprocess/source-phases.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-source-phases/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/source-phases"
python3 ricebox/cozaic/test/preprocess/object-replacements.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-object-lists/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/object-replacements"
python3 ricebox/cozaic/test/preprocess/expansion-and-includes.py \
  --compiler "$out/bin/cozaic" --baseline "$c2_before" \
  --reference-root "$reference_root" --results "$out/cpp"
python3 ricebox/cozaic/test/language/integer-model.py \
  --compiler "$out/bin/cozaic" --baseline "$c3_before" \
  --reference-root "$reference_root" --results "$out/integer-model"
python3 ricebox/cozaic/test/language/lp64-transport.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --typedef-baseline /path/to/pre-scalar-typedefs/cozaic \
  --half-baseline /path/to/pre-unsigned-short-transport/cozaic \
  --results "$out/lp64"
python3 ricebox/cozaic/test/language/lp64-compare.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-compare"
python3 ricebox/cozaic/test/language/lp64-truth.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-truth"
python3 ricebox/cozaic/test/language/lp64-bitwise.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-bitwise"
python3 ricebox/cozaic/test/language/lp64-addsub.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-addsub"
python3 ricebox/cozaic/test/language/lp64-shift.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-shift"
python3 ricebox/cozaic/test/language/lp64-multiply.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-multiply"
python3 ricebox/cozaic/test/language/lp64-division.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-division"
python3 ricebox/cozaic/test/language/lp64-literal-suffix.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --hex-baseline /path/to/pre-full-width-hex/cozaic --tokenizer /path/to/clang \
  --results "$out/lp64-literal-suffix"
python3 ricebox/cozaic/test/language/lp64-long-long.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-long-long/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/lp64-long-long"
python3 ricebox/cozaic/test/language/local-const.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-local-const/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/local-const"
python3 ricebox/cozaic/test/language/qword-updates.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-qword-updates/cozaic \
  --and-baseline /path/to/pre-qword-and/cozaic --tokenizer /path/to/clang \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/qword-updates"
python3 ricebox/cozaic/test/language/width-casts.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-width-casts/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/width-casts"
python3 ricebox/cozaic/test/language/builtin-ctz.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-ctz/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/ctz"
python3 ricebox/cozaic/test/language/static-inline.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-static-inline/cozaic \
  --baseline-core /path/to/pre-static-inline/src/compiler.c \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/static-inline"
python3 ricebox/cozaic/test/language/static-definitions.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-plain-static/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/static-definitions"
python3 ricebox/cozaic/test/language/pointer-carrier.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-pointer-carrier/cozaic \
  --local-baseline /path/to/pre-local-pointer-carrier/cozaic \
  --uchar-baseline /path/to/pre-unsigned-char-pointer/cozaic \
  --mutable-baseline /path/to/pre-fixed-store/cozaic \
  --plain-baseline /path/to/pre-plain-char/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/pointer-carrier"
python3 ricebox/cozaic/test/language/byte-index.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-byte-index/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/byte-index"
python3 ricebox/cozaic/test/language/byte-offset.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-direct-byte-offset/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/byte-offset"
python3 ricebox/cozaic/test/language/last-slash.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-last-slash/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/last-slash"
python3 ricebox/cozaic/test/language/for-update.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-for-update/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/for-update"
python3 ricebox/cozaic/test/language/plain-char.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-plain-char/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/plain-char"
python3 ricebox/cozaic/test/language/slen.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-byte-cursors/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/slen"
python3 ricebox/cozaic/test/language/string-arguments.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-string-arguments/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/string-arguments"
python3 ricebox/cozaic/test/language/borrowed-callbacks.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-callbacks/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/borrowed-callbacks"
python3 ricebox/cozaic/test/language/static-data.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-static-data/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/static-data"
python3 ricebox/cozaic/test/language/mutable-results.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-mutable-result/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/mutable-results"
python3 ricebox/cozaic/test/language/word-out.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-word-out/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/word-out"
python3 ricebox/cozaic/test/language/mutable-local.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-mutable-local/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/mutable-local"
python3 ricebox/cozaic/test/language/pointer-choice.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-pointer-choice/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/pointer-choice"
python3 ricebox/cozaic/test/language/pointer-if.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-pointer-if/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/pointer-if"
python3 ricebox/cozaic/test/language/pointer-assign.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-pointer-assign/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/pointer-assign"
python3 ricebox/cozaic/test/language/local-byte-index.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-local-byte-index/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/local-byte-index"
python3 ricebox/cozaic/test/language/qword-postfix.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-qword-postfix/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/qword-postfix"
python3 ricebox/cozaic/test/language/const-char-view.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-const-char-view/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/const-char-view"
python3 ricebox/cozaic/test/language/char-view-offset.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-char-view-offset/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/char-view-offset"
python3 ricebox/cozaic/test/language/qword-for-update.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-qword-for-update/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --tokenizer /path/to/clang \
  --results "$out/qword-for-update"
python3 ricebox/cozaic/test/language/ld64-copy.py \
  --compiler "$out/bin/cozaic" --baseline /path/to/pre-ld64-copy/cozaic \
  --ld32-baseline /path/to/pre-ld32-copy/cozaic \
  --store-baseline /path/to/pre-fixed-store/cozaic \
  --half-baseline /path/to/pre-unsigned-short-transport/cozaic \
  --reference-root /path/to/unpacked/ricebox/root --results "$out/ld64-copy"
python3 ricebox/cozaic/test/language/lp64-unary-sign.py \
  --compiler "$out/bin/cozaic" --reference-root /path/to/unpacked/ricebox/root \
  --results "$out/lp64-unary-sign"
COZAIC_WASM="$out/bin/cozaic.wasm" HEADER_NATIVE="$out/headers-native" \
  COMPAT_ORACLE_ARTIFACTS="$out/compat" FTP_ORACLE_ARTIFACTS="$out/ftp" \
  CPIO_ORACLE_ARTIFACTS="$out/cpio" \
  SPLICE_ORACLE_ARTIFACTS="$out/macro-splices" \
  PHASE2_ORACLE_ARTIFACTS="$out/phase2" \
  SOURCE_PHASE_ORACLE_ARTIFACTS="$out/source-phases" \
  OBJECT_REPLACEMENT_ORACLE_ARTIFACTS="$out/object-replacements" \
  FORMAL_JOIN_ARTIFACTS="$out/macro-splices/formal-joins" \
  BODY_JOIN_ARTIFACTS="$out/macro-splices/body-joins" \
  CONDITIONAL_JOIN_ARTIFACTS="$out/conditional-joins" \
  INCLUDE_ROOT_ARTIFACTS="$out/include-roots" \
  WORD_PREPROCESS_ARTIFACTS="$out/source-numbers" \
  GROUP_SOURCE_ARTIFACTS="$out/source-groups" \
  LP64_ORACLE_ARTIFACTS="$out/lp64" \
  LP64_COMPARE_ORACLE_ARTIFACTS="$out/lp64-compare" \
  LP64_TRUTH_ORACLE_ARTIFACTS="$out/lp64-truth" \
  LP64_BITWISE_ORACLE_ARTIFACTS="$out/lp64-bitwise" \
  LP64_ADDSUB_ORACLE_ARTIFACTS="$out/lp64-addsub" \
  LP64_SHIFT_ORACLE_ARTIFACTS="$out/lp64-shift" \
  LP64_MULTIPLY_ORACLE_ARTIFACTS="$out/lp64-multiply" \
  LP64_DIVISION_ORACLE_ARTIFACTS="$out/lp64-division" \
  LP64_LITERAL_ORACLE_ARTIFACTS="$out/lp64-literal-suffix" \
  LOCAL_CONST_ORACLE_ARTIFACTS="$out/local-const" \
  QWORD_UPDATES_ORACLE_ARTIFACTS="$out/qword-updates" \
  WIDTH_CASTS_ORACLE_ARTIFACTS="$out/width-casts" \
  CTZ_ORACLE_ARTIFACTS="$out/ctz" \
  STATIC_INLINE_ORACLE_ARTIFACTS="$out/static-inline" \
  STATIC_DEFINITIONS_ORACLE_ARTIFACTS="$out/static-definitions" \
  POINTER_CARRIER_ORACLE_ARTIFACTS="$out/pointer-carrier" \
  BYTE_INDEX_ORACLE_ARTIFACTS="$out/byte-index" \
  BYTE_OFFSET_ORACLE_ARTIFACTS="$out/byte-offset" \
  LAST_SLASH_ORACLE_ARTIFACTS="$out/last-slash" \
  FOR_UPDATE_ORACLE_ARTIFACTS="$out/for-update" \
  PLAIN_CHAR_ORACLE_ARTIFACTS="$out/plain-char" \
  SLEN_ORACLE_ARTIFACTS="$out/slen" STRING_ARGUMENT_ORACLE_ARTIFACTS="$out/string-arguments" \
  BORROWED_CALLBACK_ORACLE_ARTIFACTS="$out/borrowed-callbacks" \
  STATIC_DATA_ORACLE_ARTIFACTS="$out/static-data" \
  MUTABLE_RESULT_ORACLE_ARTIFACTS="$out/mutable-results" \
  WORD_OUT_ORACLE_ARTIFACTS="$out/word-out" \
  MUTABLE_LOCAL_ORACLE_ARTIFACTS="$out/mutable-local" \
  POINTER_CHOICE_ORACLE_ARTIFACTS="$out/pointer-choice" \
  POINTER_IF_ORACLE_ARTIFACTS="$out/pointer-if" \
  POINTER_ASSIGN_ORACLE_ARTIFACTS="$out/pointer-assign" \
  LOCAL_BYTE_INDEX_ORACLE_ARTIFACTS="$out/local-byte-index" \
  QWORD_POSTFIX_ORACLE_ARTIFACTS="$out/qword-postfix" \
  CONST_CHAR_VIEW_ORACLE_ARTIFACTS="$out/const-char-view" \
  QWORD_FOR_UPDATE_ORACLE_ARTIFACTS="$out/qword-for-update" \
  CHAR_VIEW_OFFSET_ORACLE_ARTIFACTS="$out/char-view-offset" \
  LD64_COPY_ORACLE_ARTIFACTS="$out/ld64-copy" \
  LP64_LONG_LONG_ORACLE_ARTIFACTS="$out/lp64-long-long" \
  LP64_UNARY_ORACLE_ARTIFACTS="$out/lp64-unary-sign" \
  ELF_ORACLE_ARTIFACTS="$out/elf" ERRNO_ORACLE_ARTIFACTS="$out/errno" \
  OUT_DIR="$out/headers-web" \
  node ricebox/cozaic/test/browser/chrome-compile-pipeline.cjs
```

The native and browser test entries audit the emitted x86-64 ET_REL objects for six
ordinary language fixtures. The shared test reads ELF symbol ranges,
storage and relocation fields directly and uses GNU objdump to decode
instructions inside those ranges. It checks selected current lowering
shapes: octal immediates and masks, signed byte materialization, enum
values without enumerator storage, signed/unsigned divide and shift,
full-width scalar transport and width conversion, and
exact PLT32/GOTPCREL call and load sites. For example, `037777777777` is
`2^32-1`, and shifting `0xfffffff0` right by three gives `0xfffffffe`
under the pinned signed profile but `0x1ffffffe` as unsigned. A four-byte
PC-relative operand starting at `P` is relative to `P+4` when executed,
so the audit checks that its relocation uses addend `-4`. The native
entry builds three valid source edits that change a value or signedness and
must be rejected by the shape audit.

The linked fixture checks and pinned GCC/Make tests independently check
behavior. The opcode checks do not require whole-object golden bytes,
GCC's instruction sequence, or optimal code; update the local shape
expectation when an independently verified equivalent lowering replaces it.

See [native project measurements](perf/native-projects.md) for compiler-only timings and verified workload coverage.

Run `python3 ricebox/cozaic/test/abi/symbol-visibility.py --cozaic "$out/bin/cozaic"` for the GNU visibility and independent shared-ELF gate.

Run `python3 ricebox/cozaic/test/preprocess/wide-source.py --wide "$wide/bin/cozaic" --compact "$out/bin/cozaic"` to test wide physical source offsets, original diagnostics and output retention after a refusal.

### Long macro replacements

Use the compact native build and a native build with
`COZAIC_NATIVE_PROFILE=wide`. The regression checks scope,
stringification, paste, diagnostics and Plan compaction. For an optional
upstream witness, pass the path to the untouched SQLite 3.54.1
`sqlite3.c`. It tests the original `OPFLG_INITIALIZER` and
`WRITE_UTF8` definitions independently of compiling the amalgamation.

```sh
python3 ricebox/cozaic/test/preprocess/long-replacements.py \
  --compact "$out/compact/cozaic" --wide "$out/wide/cozaic" \
  --sqlite-amalgamation /path/to/sqlite-amalgamation-3540100/sqlite3.c
```
