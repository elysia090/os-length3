# Reproduce the checks

Run commands from the repository root on x86-64 Linux. Preserve the tested
Git revision and keep results outside the source tree. The examples below
share the same `out` directory from the first block. They use different
output subdirectories.

## Local compiler and ELF checks

Use a C11 host compiler, Clang with a wasm32 backend, LLD's `wasm-ld`,
Python 3, GNU Make and binutils. `WASM_CLANG` and `WASM_LD` may select
explicit binaries. Set `CC` or leave it at its default, `cc`.

```sh
out=$(mktemp -d)
sh ricebox/cozaic/build.sh "$out/bin"
for profile in wide large; do
  COZAIC_NATIVE_PROFILE=$profile sh ricebox/cozaic/build.sh "$out/$profile"
done
python3 ricebox/cozaic/test/run.py --compact "$out/bin" --wide "$out/wide" --large "$out/large"
python3 ricebox/cozaic/test/cli/cli.test.py
for generator in generate loops nests towers flow memory calls; do
  python3 ricebox/cozaic/test/random/compare.py --cozaic "$out/bin/cozaic" --generator $generator.py --count 300
done
python3 ricebox/cozaic/test/random/compare.py --cozaic "$out/bin/cozaic" --generator records.py --mixed --count 300
python3 ricebox/cozaic/test/random/directives.py --cozaic "$out/wide/cozaic" --count 1000
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/run.py \
  --cozaic "$out/bin/cozaic" --header --report "$out/abi"
"${CC:-cc}" -std=c11 -O2 ricebox/cozaic/test/abi/elf-section-headers.c \
  $(find ricebox/cozaic/src/compiler ricebox/cozaic/src/preprocess -name '*.c' ! -path '*/elf/*') \
  -o "$out/elf-section-headers"
"$out/elf-section-headers"
```

`run.py` runs every check of the command line, the preprocessor, the language
and the objects side by side. One that needs an input it was not given, such
as the reference root below, is named and not counted as passed. The language
check runs programs under both compilers, and holds the list of units that
must compile and of those that must be rejected, with the diagnostic. The
random programs have no undefined behavior, so any difference from the
reference compiler is a defect; `--first` selects other seeds. A mixed run
also lets each compiler call what the other compiled. The random directives
compare the tokens that both preprocessors leave. The CLI test uses the
real native driver and preprocessor to force write and rollback failures,
and links one object from the real compiler when `--core` names its source or object. The independent ABI
runner inspects the object structure, executes mixed objects, and
checks no-op and selective Make rebuilds. The section-header test compares
serialized bytes with an independent writer at each capacity in its
fixture. None of these checks times the compiler.

## Hostile programs

A page compiles what someone typed, in one process that lives on. This gives
it programs that are wrong in every way: the tests' own, cut, joined and
altered, with more of whatever reaches new code. It needs GCC with its
sanitizers, and starts with a program that must compile, whose object must
come out the same after each batch.

```sh
python3 ricebox/cozaic/test/random/hostile.py --seconds 60 --keep "$out/hostile"
```

A fault, a program that takes seconds and anything left behind are defects.
Five minutes on four cores try about 1.5 million programs, of which a tenth
compile.

## Native and Wasm hosts

The module must produce the same bytes and the same diagnostics as the CLI.
Any directory of C files will do:

```sh
mkdir -p "$out/random"
for seed in $(seq 1 100); do
  python3 ricebox/cozaic/test/random/generate.py $seed > "$out/random/$seed.c"
done
node ricebox/cozaic/test/random/hosts.cjs "$out/bin/cozaic" "$out/bin/cozaic.wasm" "$out/random"
```

## Browser objects

Use Node.js, Playwright and Chrome or Chromium. `PLAYWRIGHT` can point
to the installed Node module, and `CHROME` to a browser executable; if
unset the runner uses normal module resolution and Playwright's browser.
This test serves the Wasm compiler on a local loopback server.

```sh
COZAIC_WASM="$out/bin/cozaic.wasm" COZAIC_CLI="$out/bin/cozaic" OUT_DIR="$out/chrome" \
  node ricebox/cozaic/test/browser/chrome-elf-abi.cjs \
    ricebox/cozaic/test/abi/fixture/core.c ricebox/cozaic/test/abi/fixture/peer.c
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/link-objects.py \
  --objects "$out/chrome" --report "$out/browser-abi"
```

The Worker runs the raw compiler on the same input, checks zero Wasm
imports and compares the complete ELF bytes with the CLI outputs. The
second command links and runs the Worker-produced objects **on Linux**.
It does not test executing an ELF inside the browser.

To exercise the preprocessor in the Worker too, first produce its
matching native fixtures and run the separate pipeline:

```sh
python3 ricebox/cozaic/test/cli/make-dependency-rebuilds.py \
  --compiler "$out/bin/cozaic" --results "$out/header-native"
COZAIC_WASM="$out/bin/cozaic.wasm" HEADER_NATIVE="$out/header-native" OUT_DIR="$out/chrome-preprocess" \
  node ricebox/cozaic/test/browser/chrome-compile-pipeline.cjs
```

Test-specific `*_ARTIFACTS` environment variables in the runner add native
manifests for further replay. Only enabled cases count as tested.

## Pinned hosted inputs

The broader tests require the unpacked Ricebox x86-64 reference root.
`why/build/fetch-root.ts` downloads the pinned one as an archive, whose
`root/` is the directory to give. With `--reference-root`, `test/run.py`
also preprocesses every header of it and compares with its own GCC, and
runs the calling convention's fixtures. The root has
GCC 16.2.0 for `x86_64-alpine-linux-musl`, musl 1.2.6 headers and
libraries, GNU Make 4.4.1 and the root's GNU binutils. Supply the
absolute directory in `REFERENCE_ROOT`. For hosted release tests also
supply the executable matching musl loader in `REFERENCE_LOADER` and
the upstream `zlib-1.4.tar.xz` and `inih-r62.tar.gz` paths in
`ZLIB_ARCHIVE` and `INIH_ARCHIVE`. The
[Distribution source pins](../../distribution/pins/sources.env) and
[hosted release script](../test/abi/hosted-release.py) specify the
archive hashes; these scripts do not fetch inputs. The root tools need
to be runnable on the test machine.

```sh
: "${REFERENCE_ROOT:?set the absolute path to the pinned Ricebox reference root}"
python3 ricebox/cozaic/test/language/translation-limits.py \
  --compiler "$out/bin/cozaic" --reference-root "$REFERENCE_ROOT" --results "$out/translation-limits"
python3 ricebox/cozaic/test/abi/numeric-facilities.py \
  --compiler "$out/bin/cozaic" --reference-root "$REFERENCE_ROOT" --results "$out/numeric-facilities"
TRANSLATION_LIMIT_ARTIFACTS="$out/translation-limits" NUMERIC_FACILITY_ARTIFACTS="$out/numeric-facilities" \
  COZAIC_WASM="$out/bin/cozaic.wasm" HEADER_NATIVE="$out/header-native" OUT_DIR="$out/chrome-hosted" \
  node ricebox/cozaic/test/browser/chrome-compile-pipeline.cjs
```

These are bounded witnesses: a combined translation-limit program and
the tested hosted numeric/library interfaces. Broader corpus work is
not implied by either result. To compile and link a configured upstream
library and replay its outputs:

```sh
: "${REFERENCE_LOADER:?set the matching musl loader path}"
: "${ZLIB_ARCHIVE:?set the path to the pinned zlib source archive}"
: "${INIH_ARCHIVE:?set the path to the pinned inih source archive}"
python3 ricebox/cozaic/test/abi/hosted-release.py \
  --compiler "$out/bin/cozaic" --reference-root "$REFERENCE_ROOT" --loader "$REFERENCE_LOADER" \
  --zlib-archive "$ZLIB_ARCHIVE" --inih-archive "$INIH_ARCHIVE" --results "$out/hosted-release"
HOSTED_RELEASE_ARTIFACTS="$out/hosted-release" COZAIC_WASM="$out/bin/cozaic.wasm" \
  HEADER_NATIVE="$out/header-native" OUT_DIR="$out/chrome-release" \
  node ricebox/cozaic/test/browser/chrome-compile-pipeline.cjs
```

## Native bootstrap

```sh
COZAIC_NATIVE_PROFILE=wide sh ricebox/cozaic/build.sh "$out/seed"
python3 ricebox/cozaic/test/abi/native-bootstrap.py \
  --seed "$out/seed/cozaic" --reference-root "$REFERENCE_ROOT" --results "$out/bootstrap"
```

The seed compiles every native translation unit; GNU ld links them
into Stage 1. Stage 1 repeats the same build to produce Stage 2. The gate
requires equal stage objects, depfiles, and executables. Each of the seed,
Stage 1 and Stage 2 also emits the same atomic runtime object and runs
a linked witness beyond the compact index bounds. The hashes are in
`$out/bootstrap/manifest.json`. This does not measure compiler speed or test
browser self-compilation.

## Reproduce performance measurements

| Record | Clock and scope |
| --- | --- |
| [Generated code](../test/perf/generated-code.md) | Whole runs of programs whose library Cozaic compiled, next to the same programs built by GCC. |
| [Native projects](../test/perf/native-projects.md) | Fresh native processes, from source to objects. Use the named upstream versions, target headers and workload coverage. The SQLite harness builds the original amalgamation with the native **large** profile and checks an independent SQL/runtime oracle before timing. |
| [ELF writer and core](../test/perf/elf.md) | Matched source, native and Chrome compiler processes, with distinct resident and startup-inclusive clocks. Use the revisions, compiler builds and browser tier given with each experiment. |
| [Preprocessor](../test/perf/preprocessing.md) | Matched preprocessing corpus and output checks, with macro and line-location controls. Distinguishes source work from wall time. |

These records specify the measured binaries, compiler options, clock
boundaries and workload when available. Results are limited to those
inputs. A candidate, a capacity-specific run or a selected translation
unit does not stand for a released compiler, the compact Wasm module
or a full project build. Do not compare a resident core number with
fresh-process time as a browser/native ratio. Do not time a compiler
arm that silently omits rejected files, or use equal object bytes as
evidence of equal wall time.
