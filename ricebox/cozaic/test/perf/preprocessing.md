# Preprocessing and identifier lookup performance

The baseline is `910991f9`. The preprocessing comparison times the raw
preprocessor for an already available source file and copies the
expanded bytes into owned storage. It uses GCC 16.2.1 for the native
binary and Chrome 158.0.8127.88 for the Wasm Worker. Each candidate is
paired with the baseline in 16 alternating four-run blocks on one
logical CPU. Every sample checks expanded byte length and digest.
The regression suites check exact bytes and physical source locations.

## Observed timings

The percentages are median paired changes for the final combined
preprocessor. Rows with two timings show median microseconds per
translation. The last two rows use the independent resident ELF
benchmark on a table of 96 names.

| Input | Native | Chrome Worker |
| --- | ---: | ---: |
| Small TU, musl preset | −41% | −45% |
| `stack.c`, musl preset | −10% | −23% |
| Unchanged `word.h` | −17% | −24% |
| Pinned errno definitions | −11% | −18% |
| 256 equal-prefix definitions | −78% | −84% |
| Repeated removal of a 160-token replacement | +3% | −7% |
| 256 `__LINE__` expansions | 1,409 → 112 µs | 1,329 → 166 µs |
| 512 `__LINE__` expansions | 5,250 → 220 µs | 5,443 → 387 µs |
| 1,024 `__LINE__` expansions | 21,565 → 450 µs | 18,179 → 628 µs |
| CRLF, splices and out-of-order line queries | 9,703 → 1,955 µs | 15,522 → 2,884 µs |
| Late local name, 257 repeated updates | −69% | −59% |
| Late function name, 257 calls | −60% | −52% |

In the second preprocessing series, the Chrome/native median ratio on
`stack.c` with the musl preset moved from 1.17 to 1.01. The unconfigured
small and stack controls had no consistent slowdown across the
comparison. The combined Wasm has 61 initial pages and zero imports.
The final resident ELF replay measured about 2% more time in Chrome
on `core.c` and `keywords.c`. Starting the function index at twelve
entries did not resolve the `core.c` difference in a direct comparison,
so the implementation uses eight. The cold intervals for `core.c`
and `other.c` included parity on both hosts.

## Work bounds

- The live initial-byte count rejects ordinary names before reading a
  definition row. With only the 28 musl profile macros, all 419 name
  tokens in `stack.c` take this path. Definitions with the same initial
  bytes still use the full spelling hash. The bucket load stays at or
  below one half. Exact spelling checks cover collisions, and UCN
  equivalents keep their code-point comparison.
- `#undef` repairs the deleted name's probe cluster and frees its plan
  range without moving any other replacement. Adjacent free ranges
  coalesce at retirement. When the tail is too short, a complete
  validated replacement reuses a fitting range, or packs the surviving
  suffix if none fits. Capacity is charged to live plans, not holes.
  The fixed target definitions restore a separate immutable snapshot.
- The per-frame physical line cursor consumes a forward span once.
  Backward queries use a lazy checkpoint every 4 KiB of physical
  source, including across splices. Binary search picks the last
  checkpoint at or before a logical offset. A backward query then
  examines at most one physical interval plus an encoding boundary.
  The sum of indexed physical file lengths is bounded by the raw
  source arena.
- The function table and the local binding table retain declaration
  IDs. Their indices start at eight live names. Locals enter and leave
  in lexical order, and the newest live binding wins in each search.
  Small bodies use the existing scan. Native and Worker objects agree
  with the baseline, including when a borrowed callback hides a global
  function of the same name.

## Reproduce

Use a baseline checkout of `910991f9`, a candidate checkout, and the
pinned GCC 16.2.0/Make 4.4.1 musl reference root. Run
`test/preprocess/expansion-and-includes.py` against the two compilers
to produce the preprocessor cases. The two build commands should use
the same host compiler, Clang and Wasm linker.

```sh
# Run from the candidate's ricebox/cozaic directory.
export CHROME=/path/to/chrome
export PLAYWRIGHT=/path/to/node_modules/playwright
baseline=/path/to/baseline/ricebox/cozaic
candidate="$PWD"
reference=/path/to/pinned/musl/root
work="$(mktemp -d)"

for variant in baseline candidate; do
  case "$variant" in
    baseline) checkout="$baseline" ;;
    candidate) checkout="$candidate" ;;
  esac
  sh "$checkout/build.sh" "$work/$variant"
  src="$checkout/src"
  # The pinned 910991f9 checkout uses the old source layout.
  case "$variant" in
    baseline)
      set -- "$src/compiler_core.h" "$src/preprocess.h" "$src/c_x86_64_elf.c" \
        "$src/preprocess.c" "$src/pp_condition.c" "$src/pp_macros.c" ;;
    candidate)
      set -- "$src/compiler/core.h" "$src/preprocess/preprocess.h" $(find "$src/compiler" -name "*.c") \
        "$src/preprocess/preprocess.c" "$src/preprocess/condition.c" "$src/preprocess/macros.c" ;;
  esac
  core_header=$1 pp_header=$2; shift 2
  cc -std=c11 -O2 -include "$core_header" -include "$pp_header" \
    test/perf/preprocessing-resident.c "$@" -o "$work/$variant/resident"
done

python3 test/preprocess/expansion-and-includes.py \
  --compiler "$work/candidate/cozaic" --baseline "$work/baseline/cozaic" \
  --reference-root "$reference" --results "$work/cpp"
python3 test/perf/preprocessing-corpus.py \
  --reference-root "$reference" --cpp-artifacts "$work/cpp" --out "$work/corpus"

taskset -c 5 node test/perf/preprocessing-benchmark.cjs "$work" macros
taskset -c 5 node test/perf/preprocessing-benchmark.cjs "$work" lines
taskset -c 5 python3 test/perf/elf.py --identifier-lookup \
  "$baseline" "$candidate" "$work/identifiers"
```

Select an available logical CPU for the paired runs. The preprocessor
reports resident microseconds per translation and writes the paired
ratios to `macros-timings.json` and `lines-timings.json`. The ELF
benchmark writes resident and cold results separately. The generated
programs are used by the correctness tests.

## Hosted release input scanning

The Chrome profile of `crc32.c` on `06439764` attributed 47% of
preprocessing samples to physical input normalization and 38% to
`advance`, which includes finding logical line boundaries. zlib's
generated CRC table accounts for most of the physical input of that
translation unit.

The physical scanner checks a bounded word for non-ASCII bytes, NUL,
carriage returns, potential trigraphs and backslashes. Until the file
is known to require structured scanning, it also checks for the opening
bytes of directives, block comments and reserved macro tokens. The
logical scanner skips words without newlines, slashes or quotes.
A word with a possible match goes to the scalar checks. This preserves
cross-word tokens, source locations and the order of diagnostics.

The hosted release corpus supplied the original sources and headers
from zlib 1.4 and inih r62. A resident in-memory provider supplied those
bytes for 14 paired samples per translation unit. Both hosts copied
the ELF into a reusable buffer after each measured full compilation.
Chrome 158 and GCC 16.2.1 used the same logical CPU.

| Measured phase | Native median reduction | Chrome median reduction |
| --- | ---: | ---: |
| Preprocessing across 19 units | 29.5% | 28.8% |
| Preprocessing and compilation across 19 units | 25.1% | 23.7% |
| Full compilation of `crc32.c` | 5.62 → 3.04 ms | 6.44 → 3.29 ms |

All 19 objects and dependency lists matched the baseline, and the
actual Chrome project Worker passed seven archive and link plans.
The phase tests match LF and CRLF splices, trigraphs, physical
diagnostics and retained output after rejection, including invalid
bytes at all eight word positions.

The existing macro and line benchmarks also matched output digests.
The mapped line stress input was within 1% in both hosts. All
other median timings in those suites decreased.

## Reusing preprocessing scan results

The logical-line scan reports where its leading trivia ends and the
extent of the first block comment on the line. Directive recognition
and compact rendering reuse those coordinates. Recompute them when a
macro invocation advances into another logical line. The block
comment terminator scan checks eight candidate starts only when nine
bytes are within bounds, then checks candidate bytes in source order.

On an i7-10510U with Chrome 158.0.8127.88, the isolated comment change
reduced the paired median warm Worker time by 5.88%, 4.03%, and 3.98%
for hosted zlib 1.4 adler32, inflate, and deflate (two launches, 160
pairs each; same source and musl headers, input submission to owned
ELF receipt). The small core input was 1.82% slower by the same measure;
not all inputs improve. Both variants produced the same ELF bytes for
all seven checked inputs and passed independent GCC/musl link and
execution tests. This is not a general throughput claim or a comparison
of generated code speed.

## Indexing source file identities and dependency positions

Only admitted canonical file names enter the bounded path index. A hash
selects a probe sequence, not an identity: equality still compares the
complete spelling. The search order, ability to probe for absence at
capacity, and first admission order are unchanged. Built-in files are
not exposed as dependencies; their presence no longer requires rescanning
the file table for each dependency ordinal.

Instrumented hosted zlib 1.4 adler32, deflate and inflate visited
158, 183 and 200 occupied file rows before, and 12 each through the new
index. On a full file table with a built-in header and 62 external
headers, dependency gathering visited 4,156 (-MD) or 8,312 (-MMD) file
rows before, and now uses 126 or 252 direct lookups. These are operation
counts, not wall-time multipliers. Run
`test/preprocess/file-index.py --compiler /path/to/cozaic` for full
capacity, a complete hash collision, dependency order and output
retention.
