# Cozaic ELF and ABI tests

Local, original fixture sources only. These checks are separate from the compiler under test. GCC is an independent oracle and ordinary final linker driver, not a source or binary incorporated into Cozaic. The suite exercises Linux x86-64 SysV, not Windows/Mach-O, raw firmware, kernel ABI, arbitrary C, or browser execution of the linked ELF.

## Full local candidate

Run the [local compiler and ELF checks](../../docs/reproduce.md#local-compiler-and-elf-checks)
from the repository root. To run only the independent GCC control:

```sh
out=$(mktemp -d)
PYTHONDONTWRITEBYTECODE=1 python3 ricebox/cozaic/test/abi/run.py \
  --oracle-only --cc gcc --header --report "$out/gcc-abi"
```

The report contains ELF inspection, Make results and the linked program's
output. The input fixture is copied to a temporary directory.

The local driver must support objects with explicit and default depfiles, e.g. cozaic -c core.c -o build/core.o -MMD -MF build/core.d and cozaic -c peer.c -o build/peer.o -MMD. The optional --header lane supplies one quoted relative include with a small function definition and no macros, then edits the header. The header lane is also checked on the current local compiler; it stays separate from the raw object ABI fixture. --ldflags=-no-pie selects the optional old-style ET_EXEC local link; normal GCC on Debian links PIE.

1. Build the two narrow C sources with Cozaic; build a separate native oracle program and assembly calling convention checker with GCC. A link must succeed; then the executable checks 84 arithmetic vectors, live/nested outgoing calls, six scalar general-purpose arguments (including top-bit values), actual pre-prologue SysV RSP modulo 16, saved rbp/rbx/r12–15, void calls, short-circuit side effects/skipped division, normalized Boolean OR, one-evaluation array lvalue write, signed control flow and unsigned division/remainder.
2. Independently parse the ELF headers/symbols/relocations. The objects must be little-endian ELF64 x86-64 ET_REL with executable non-writable .text and defined global function symbols, undefined external callees and proper .rela.text/symtab linkage. Require eight R_X86_64_PLT32 call-site relocations on e8 relative-call immediate fields with addend -4. Preserve GNU readelf and objdump reports. Record, rather than require, the optional .note.GNU-stack marker. An object-only recompile with a different output filename, no dependency-file flags, and empty PATH must produce the same bytes.
3. Run Make cold, verify both emitted source depfiles, verify mtimes stay unchanged on no-op Make, append a comment to the peer source in a temporary copy, and prove only peer.o and dependent mixed binary rebuild. Both linked executables must still pass. Optional header lane verifies only header.o + its own dependent executable rebuild, checking behavior 11 to 19.
4. Invoke the compiler twice on each of eight malformed/unsupported input sources (type and call constraints, 128 parameters, and syntax errors). Require deterministic diagnostics/nonzero status and no new object or depfile. The GCC oracle mode intentionally does not run this subset rejection test.

## Browser-emitted objects

Place bytes from the actual browser compiler in a local directory as core.o and peer.o. This suite does not treat the object bytes as an executable until explicitly linked under Linux:

    python3 link-objects.py --objects /local/browser-output --report browser-object-report

Optionally use --reference-objects /local/native-output to assert entire browser/native object equality per identical input. This runs Steps 1–2 against supplied outputs without pretending to test Make/CLI from the browser. readelf inspection and Linux linking are independent of the compiler in the browser. No timing is claimed.

To check the same browser-generated objects under the pinned Ricebox Linux
rather than the workstation's Linux, generate a self-contained test script:

    PYTHONDONTWRITEBYTECODE=1 python3 prompt-mixed.py --objects /local/browser-output > mixed.sh

Run that script inside the matching native Ricebox archive and the matching
web root's Forge Prompt. Compare exit status and every stdout byte,
including both object hashes, the final executable hash, and the oracle
program's result. The script performs the downstream link and run only;
it does not put Cozaic itself inside Sods.

The separate `stack/run.sh` checks 7, 8, 9, 12 and 16 integer arguments
in both call directions, plus exact entry alignment and live nested calls.
Run it with either the native compiler executable or a browser-generated
`stack.o`; the reference links and runs the latter without recompiling it.


## Native bootstrap

Run on x86-64 Linux with a wide-profile native seed from this tree and the pinned
GCC 16.2.0 / musl 1.2.6 Ricebox root. The results directory must not
exist. From the repository root:

```sh
COZAIC_NATIVE_PROFILE=wide sh ricebox/cozaic/build.sh "$out/seed"
python3 ricebox/cozaic/test/abi/native-bootstrap.py \
  --seed "$out/seed/cozaic" --reference-root "$reference_root" \
  --results "$out/bootstrap"
```

Each stage compiles the unmodified five native source files independently
with Cozaic and empty `PATH`. Both stages use the seed profile
(`-DCOZAIC_WIDE_HOST=1`). GNU ld receives the same ordered objects
and explicitly named startup/runtime objects each time. Byte checks cover
the five ELF objects, five Make depfiles, linked compiler and atomic
runtime object. The
seed and both stages also link and run a two-file witness with a 64-bit
value, tag and string reference beyond the compact token/source-index
bounds. A diagnostic after those bounds and an oversized input must
leave the previous object and depfile intact. The manifest records
toolchain and output hashes. No timing or browser self-generation is
part of this gate.

## GNU packed records

`python3 ricebox/cozaic/test/abi/packed-records.py /path/to/cozaic`
compiles matching packed types with GCC and Cozaic, then exercises all four
producer/consumer links. The witness checks unaligned member I/O, flexible
offsets, array stride, nested pointer access, stack and register transport,
indirect calls, variadic transport and rejected layout/ABI forms. The
scalar field facts are in `packed/records.h`; no compiler-specific padding
or implementation bytes serve as the expected result.
