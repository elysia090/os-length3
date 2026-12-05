# ELF section-header writer

This is a bound on **Cozaic's work publishing an ELF**, not the code the ELF will run.
The comparison changes only the final section-header writer; the compiler ABI, including
the address of the published buffer across calls to the same instance, is unchanged.

### What has to be done?

Let `D` be the prior (caller-writable on raw Wasm) output, `C=cap−n` the remaining
capacity (`n<=cap`), and `R` the concatenated nine 64-byte ELF64 records. A successful
call writes the table. If the table exhausts capacity, the old implementation publishes
`R[0:min(C,576)]` then sets the original output-capacity error at offset zero; it does
not roll back or change other bytes in the public output buffer. A pre-existing error skips the
table altogether. Neither failure may be silently converted into an empty or new object.

For `q=min(C,576)`, choose an admissible prior buffer differing from `R` in every
one of those `q` positions. Leaving any such address unwritten gives a distinguishable
result. Thus **q final destination bytes in the worst case** are necessary; not every
input needs q *changes*. Serializing complete records directly, and only the visible
prefix of at most one partial record from 64 bytes of scratch, attains that traffic
bound. We do not count that scratch as final-destination traffic. A standalone writer
with both successful and undersized capacities allowed must distinguish the two.
Without proving which full-compiler inputs reach every artificial cap, we preserve them all.

Substitute the descriptor's 32-bit fields into the ELF64 wire order. In low:high pairs
the eight little-endian words are `(name,type), (flags,0), (0,0), (offset,0), (size,0),
(link,info), (align,0), (stride,0)`. Set `w=min(floor(C/64),9)`: write exactly w
whole records, then if w<9 write C%64 bytes of the next and report failure.
Only one table reservation, no host struct casts, extra static allocation, reads of the
previous output, or per-byte capacity checks on success. Do **not** emit .text straight
into the old published buffer: a later body rejection currently preserves its bytes.
The CLI and Worker copying successful snapshots does not make that raw observation disappear.

For scalar stores of at most 8 bytes, 576 bytes require at least 72 destination stores.
That is a model, **not** a claim that these binaries reach the minimum instruction count.
In the actual GCC 14.2.0 `-O2` full-record loop, 3 qword and 10 dword destination stores
write 64 bytes (13 stores/record); the Clang 19 freestanding wasm32 loop emits
36 `i32.store8`, 5 `i32.store` and 1 `i64.store` (42/record). Both write those bytes once.
Native shifts/ORs for adjacent dynamic fields and the Wasm byte stores remain open
instruction-level opportunities. Wasm opcodes are not Chrome JIT instructions.

### Why this implementation

We compared the byte-checked baseline, a reservation for each record, and one for all
nine. A counterbalanced 12-block screen on `other`, `keywords`, `core` in native and
Chrome selected the table variant by the equal-weight geometric mean of its six
median candidate/baseline ratios. A **fresh** 36-block ABBA/BAAB confirmation used the
actual production compiler in both hosts and the unchanged repository `test/browser/raw-compiler-worker.js`.
Each sample copies the input, runs the full compiler core, and publishes an owned
object snapshot. The Worker uses its real allocation/transfer code; resident timings
exclude page scheduling and the final postMessage. Native reuses snapshot storage.
Both versions receive the same source bytes and check full objects. This does not
time preprocessing or a Linux process spawn in the resident numbers.

Baseline source tree `6f5e6cbe78e16c75d34f8343a2086c05839c51e7`. Same CPU
(Xeon Platinum 8573C, affinity 8), GCC 14.2.0, clang/wasm-ld 19, Chrome 142.0.7444.59,
default Wasm tiering. Table: microseconds, median of each block's two sample means.
Ratio: median of within-block candidate/baseline ratios, **not** division of column
medians. Brackets: 95% paired block-bootstrap percentile intervals, descriptive for
this run (not a universal speed guarantee or adjusted for multiple comparisons).

| Repository TU | Input B / ELF B | Native old→new μs; ratio [95%] | Chrome old→new μs; ratio [95%] |
|---|---:|---|---|
| other | 42 / 824 | 0.567→0.473; 0.835 [0.815, 0.886] | 4.042→3.030; 0.723 [0.704, 0.747] |
| peer | 104 / 912 | 0.983→0.892; 0.915 [0.881, 0.953] | 4.813→3.502; 0.745 [0.708, 0.779] |
| token_words | 508 / 1408 | 4.138→3.938; 0.949 [0.927, 0.985] | 9.058→8.039; 0.880 [0.850, 0.896] |
| keywords | 615 / 1552 | 5.780→5.426; 0.934 [0.914, 0.956] | 11.927→10.722; 0.883 [0.873, 0.908] |
| core | 1420 / 2696 | 12.842→12.287; 0.952 [0.945, 0.960] | 24.733→23.300; 0.951 [0.934, 0.983] |
| lp64_truth | 1367 / 2912 | 11.302→10.522; 0.940 [0.916, 0.957] | 23.309→22.474; 0.955 [0.944, 0.977] |
| stack | 4067 / 5280 | 33.583→32.265; 0.940 [0.923, 0.969] | 57.276→55.711; 0.977 [0.951, 1.012] |

The native intervals favored the measured writer on 7/7 fixtures, the Chrome
intervals on 6/7. On the largest Chrome fixture the interval crosses 1.
These are the existing supported fixture workloads, not all C compiles.

Separate 28-block AB/BA controls, fresh native CLI processes running `-c` and
fresh page-created Workers within a warm Chrome process, one compile per instance
including file/Worker startup as applicable. Values below are in μs; the bracketed intervals are unitless ratios. No resolved cold improvement or regression:

- other: native 1637.044→1582.310; 0.987 [0.960, 1.011]; Chrome 22087.500→20890.000; 0.969 [0.849, 1.148].
- core: native 1703.155→1743.945; 1.028 [0.989, 1.088]; Chrome 21937.500→22995.000; 0.980 [0.833, 1.140].

Native binary 163512→159384 B; Wasm module 141357→136834 B.
Wasm initial memory stays 61 pages (3997696 B). No change to the .text staging buffer.
The mixed native GCC link retained 84 arithmetic vectors, eight PLT32 relocations,
stack alignment, saved registers and void calls; the ordinary Make closure passed.
Native and Wasm emitted byte-identical objects on all seven TUs, including reuse in
a single Wasm instance; retaining old bytes across a subsequent body rejection and the
stable raw output address were checked separately from Worker snapshots.

### Reproduce

For the reference on the PR use the tree above (hosted commit
`fd7a2a66492516aef301e52ed42489b64430b6c7`); use the writer change by itself for
the candidate. Run from this directory on a quiet machine:

```sh
cc -std=c11 -O2 -Wall -Wextra -Werror ../abi/elf-section-headers.c -o /tmp/cozaic-shdr-check
/tmp/cozaic-shdr-check
# Same WASM_CLANG, WASM_LD, CHROME and PLAYWRIGHT settings as the existing browser tests.
taskset -c 8 python3 elf.py /old/ricebox/cozaic /new/ricebox/cozaic /tmp/new-empty-comparison
```

The C oracle uses ELF field widths to check every possible remaining byte count (0
through 577), eight starting alignments, destination canaries, length and diagnostic.
The comparison script builds both products, compares full CLI objects, verifies the
real Chrome Worker's returned bytes after each timed group, and saves the paired raw
observations, schedule and summaries. `lp64_truth` uses one identical `cc -E -P`
expansion as compiler-core input; the other six use repository file bytes directly.
The reported intervals resample the paired order block 2500 times with a fixed seed.


## C4 bounded publication and live scratch

The C4 writer copies each emitted text or name span with one capacity
calculation. For a request of `n` bytes and `r` remaining bytes, it
writes precisely `min(n,r)` destination bytes from the distinct source
span. Any shorter visible prefix could be distinguished by its prior
contents. The writer reports overflow only after publishing that
prefix. A prior diagnostic bypasses publication. The local byte oracle
checked 1,568 combinations of start, capacity and prior error, plus
canaries. The section-header oracle still checks its 4,624 states.

A function body initializes its live counters, writes each binding
before indexing it, and assigns both branch-patch heads on entry to a
loop. The ELF symbol pass initializes an index only for observed
function and data rows. A name offset is consumed only when its index
was assigned. The parser constructs each expression row with its type,
children and source site in a single assignment. The simple scalar
specifier path uses one lookahead and falls through to the same grammar
for combined or qualified spellings.

Run the preceding `elf.py` command with `--identifier-lookup`. For the
isolated change, compare the feature commit `76dabac7` to this commit.
For the full expansion, compare `9d2b0697` to this commit. Both runs used
36 counterbalanced resident blocks and 28 cold pairs on CPU 4 of an
i7-10510U, GCC 16.2.1, Clang 23.1.3 and Chrome 158.0.8127.88. The table
shows the median within-block new/old ratio and its 95% paired bootstrap
interval. The harness checked identical objects for every input and both
hosts. The independent C4 gate also matched all seven objects across the
measured C4 revisions and the final native and Chrome Worker builds.

| Input | C4 isolated native | C4 isolated Chrome | Full C4 native | Full C4 Chrome |
| --- | --- | --- | --- | --- |
| `other` | 0.745 [0.740, 0.750] | 0.930 [0.824, 1.021] | 0.877 [0.872, 0.889] | 0.885 [0.784, 0.962] |
| `peer` | 0.802 [0.785, 0.806] | 0.906 [0.811, 1.069] | 0.931 [0.921, 0.947] | 0.956 [0.904, 1.132] |
| `token_words` | 0.876 [0.872, 0.890] | 0.857 [0.814, 0.876] | 0.981 [0.972, 1.001] | 0.901 [0.871, 0.950] |
| `keywords` | 0.872 [0.860, 0.890] | 0.880 [0.863, 0.903] | 0.960 [0.949, 0.991] | 0.909 [0.881, 0.939] |
| `core` | 0.853 [0.843, 0.864] | 0.846 [0.834, 0.867] | 1.000 [0.979, 1.009] | 0.913 [0.883, 0.954] |
| `lp64_truth` | 0.837 [0.823, 0.847] | 0.825 [0.805, 0.863] | 0.963 [0.942, 0.974] | 0.913 [0.893, 0.948] |
| `stack` | 0.879 [0.870, 0.890] | 0.825 [0.816, 0.836] | 1.008 [1.000, 1.023] | 0.921 [0.901, 0.936] |
| `local_early` | 0.904 [0.898, 0.912] | 0.850 [0.842, 0.864] | 0.979 [0.969, 0.998] | 0.915 [0.880, 0.933] |
| `local_late` | 0.904 [0.895, 0.911] | 0.860 [0.850, 0.871] | 0.973 [0.961, 0.985] | 0.920 [0.905, 0.935] |
| `function_early` | 0.933 [0.925, 0.942] | 0.883 [0.875, 0.890] | 1.007 [0.997, 1.021] | 0.980 [0.973, 0.995] |
| `function_late` | 0.929 [0.923, 0.935] | 0.880 [0.870, 0.894] | 1.002 [0.989, 1.019] | 0.986 [0.968, 0.997] |

The isolated change improved 11/11 native and 9/11 Chrome resident
inputs by the paired intervals. None of its four cold comparisons
resolved a difference. The full expansion improved 6/11 native and
10/11 Chrome resident inputs. The native `stack` ratio was 1.008, with
a lower interval endpoint of 1.00014. Its Chrome ratio was 0.921.
The Chrome cold intervals crossed one. Chrome initial memory went
from 61 to 59 pages through C4. The final module is 223,330 bytes,
compared with 186,867 bytes at `9d2b0697`.

The old-artifact replay matched 576 preprocessor outputs, 139
diagnostics, and 131 object/dependency pairs byte-for-byte. The C4
oracle checks retained outputs on twelve constraints. The compiler
still stages its emitted machine code before ELF publication.


## File-scope names and reordered static initializers

The object-name index shares the function-name probe and the existing
cached token hash. Small tables scan their dense entries. Populated tables
probe at no more than half load and compare spelling on a hash match.
The static relocation index maps each aligned pointer slot to its live
ledger row. Ascending initializers never examine earlier references.
Replacements visit only the pointer slots within the bytes they replace.
A stale index is discarded by the live row bounds and slot backpointer.
The ledger retains source order for object reproducibility.

The declarator checks each formal name and type before body lowering.
The body binds those validated parameters without a second duplicate
search. Member place checks walk to the base once. The C4 oracle covers
both a scalar address replacement and the erasure of a nested subarray.

Compare `bf9b7c01` with this commit via `elf.py --identifier-lookup
--object-lookup`. This uses the same environment and paired protocol as
above, with 96 declarations and 257 uses for file-scope names and 1,024
pointer initializers in each ordering. Each candidate emits the exact
baseline objects. Times below are resident microseconds and paired ratios.

| Input | Native | Chrome |
| --- | --- | --- |
| `global_early` | 99.35 → 78.75  (0.779 [0.776, 0.783]) | 140.61 → 105.38  (0.759 [0.751, 0.767]) |
| `global_late` | 234.11 → 78.13  (0.336 [0.332, 0.339]) | 275.38 → 104.61  (0.376 [0.371, 0.380]) |
| `static_ascending` | 257.97 → 261.00  (1.012 [1.007, 1.018]) | 317.23 → 320.98  (1.001 [0.982, 1.015]) |
| `static_descending` | 741.99 → 268.18  (0.359 [0.357, 0.363]) | 686.33 → 327.81  (0.464 [0.459, 0.472]) |
| `stack` | 49.18 → 47.65  (0.968 [0.957, 0.985]) | 57.91 → 57.22  (0.970 [0.956, 0.996]) |
| `other` | 0.64 → 0.65  (1.016 [1.011, 1.018]) | 2.60 → 2.61  (1.041 [0.956, 1.187]) |
| `peer` | 1.27 → 1.28  (1.012 [1.010, 1.021]) | 3.43 → 3.49  (0.996 [0.966, 1.032]) |

The leading and trailing file names now take comparable time in each
host. Reordering initialization is no longer dominated by scanning prior
relocations. Native ascending, `other` and `peer` take up to about 1.6%
more time in this comparison. Initial Wasm memory uses 60 pages.


## C5 fields in the ELF and instruction writers

Two-, three-, four- and eight-byte writes reserve space once. A short
write publishes the exact available prefix, reports capacity at offset
zero and preserves any earlier diagnostic. Alignment padding reserves
its span once as well. The byte oracle checked 640 start, capacity and
field-width combinations. The section oracle passed its 4,624 states.

Reproduce with `elf.py --identifier-lookup --object-lookup`. The
isolated field-writer comparison uses the C5 feature commit
`63269280`. The full expansion uses the reviewed C4 commit
`feb431eb`. Both use the same CPU, toolchain, 36 paired resident blocks
and 28 cold pairs as the preceding C4 measurements. All 15 inputs
produce identical objects in both hosts. Ratios below are within-block
medians with paired 95% bootstrap intervals.

| Input | Writer native | Writer Chrome | C5 native | C5 Chrome |
| --- | --- | --- | --- | --- |
| `other` | 0.851 [0.850, 0.852] | 0.896 [0.779, 1.129] | 0.893 [0.891, 0.896] | 0.915 [0.817, 1.173] |
| `peer` | 0.875 [0.874, 0.876] | 0.902 [0.883, 0.922] | 0.945 [0.943, 0.948] | 0.905 [0.890, 0.921] |
| `token_words` | 0.952 [0.950, 0.954] | 0.919 [0.911, 0.930] | 1.000 [0.999, 1.002] | 0.969 [0.949, 0.980] |
| `keywords` | 0.959 [0.958, 0.961] | 0.976 [0.965, 0.987] | 1.103 [1.101, 1.109] | 1.039 [1.022, 1.049] |
| `core` | 0.973 [0.968, 0.976] | 0.928 [0.912, 0.946] | 1.036 [1.030, 1.041] | 0.958 [0.946, 0.968] |
| `lp64_truth` | 0.924 [0.922, 0.927] | 0.901 [0.892, 0.912] | 0.980 [0.977, 0.983] | 0.941 [0.931, 0.953] |
| `stack` | 0.984 [0.983, 0.985] | 0.935 [0.922, 0.944] | 1.012 [1.010, 1.014] | 0.944 [0.941, 0.947] |
| `local_early` | 0.975 [0.974, 0.976] | 0.943 [0.941, 0.947] | 1.031 [1.030, 1.033] | 1.003 [1.000, 1.009] |
| `local_late` | 0.976 [0.974, 0.977] | 0.945 [0.939, 0.951] | 1.032 [1.031, 1.033] | 1.002 [0.997, 1.012] |
| `function_early` | 0.896 [0.895, 0.897] | 0.869 [0.866, 0.873] | 0.921 [0.919, 0.921] | 0.914 [0.910, 0.917] |
| `function_late` | 0.898 [0.897, 0.899] | 0.869 [0.866, 0.874] | 0.921 [0.919, 0.921] | 0.913 [0.910, 0.917] |
| `global_early` | 0.880 [0.879, 0.881] | 0.845 [0.840, 0.848] | 0.920 [0.920, 0.923] | 0.916 [0.909, 0.923] |
| `global_late` | 0.880 [0.879, 0.881] | 0.845 [0.843, 0.850] | 0.921 [0.920, 0.922] | 0.914 [0.908, 0.922] |
| `static_ascending` | 0.893 [0.892, 0.894] | 0.824 [0.820, 0.827] | 0.842 [0.841, 0.843] | 0.796 [0.792, 0.804] |
| `static_descending` | 0.895 [0.894, 0.895] | 0.823 [0.821, 0.831] | 0.846 [0.844, 0.847] | 0.802 [0.795, 0.807] |

The integer writer improves 15/15 native and 14/15 Chrome resident
inputs, with the other Chrome interval crossing one. The full C5
expansion improves 9/15 native and 11/15 Chrome inputs. The
`keywords` input increases by about 10.3% native and 3.9% in Chrome.
The isolated and full cold intervals cross one. The final Wasm module
is 279,786 bytes, compared with 223,716 bytes for the reviewed C4
build. Both use 60 initial pages.

The final replay matched 576 preprocessor outputs, 139 retained
diagnostics, and 131 existing object/dependency pairs. The C5 gate
matches nine additional objects and fourteen constraint diagnostics
between native and the actual Chrome Worker.


## Native compilation after C6

On GCC 16.2.1 and an Intel Core i7-10510U, the C6 follow-up
`e3895185` took 6.2–6.3% longer than `f7e0311c` on the two
257-reference global fixtures. Phase timing put the increase in
function bodies. On `global_early`, retired instructions rose from
744,115 to 754,534 per compile. A probe that took the known integer
operand path before the broader type checks reduced that to 733,913.

The AST constructors also used overlapping stack stores and wide
reloads in GCC's generated code. Filling the reserved node in place
reduced `LD_BLOCKS.STORE_FORWARD` from about 1,553 to 3 events per
`global_early` compile in the isolated constructor probe. The old
`f7e0311c` compiler had about 1,555 such events. The Intel event counts
loads for which the processor could not forward a recent store.
[Intel event definition](https://github.com/intel/perfmon/blob/main/SKL/events/skylake_core.json)

The final change combines both improvements and initializes ELF
section descriptors only for sections present in the object. A
fresh `elf.py --identifier-lookup --object-lookup` comparison against
`e3895185` used the same CPU and Chrome 158, 36 paired resident blocks,
and byte-identical objects on all 15 fixtures. The median across
fixtures was 5.5% faster in native and 4.1% faster in Chrome. The
paired intervals showed improvements on 12 native and 11 Chrome
cases. The remaining intervals include parity.

| Input | Native ratio [95%] | Chrome ratio [95%] |
| --- | --- | --- |
| `core` | 0.963 [0.950, 0.975] | 0.959 [0.933, 0.973] |
| `local_late` | 0.884 [0.879, 0.897] | 0.959 [0.950, 0.972] |
| `global_early` | 0.909 [0.891, 0.915] | 0.944 [0.936, 0.956] |
| `global_late` | 0.909 [0.893, 0.914] | 0.954 [0.944, 0.965] |
| `function_early` | 0.933 [0.919, 0.944] | 0.927 [0.918, 0.938] |

In the native variant screen, the final variant also came in about
3.9% and 3.7% ahead of the pre-C6 baseline on the global fixtures.
The C6 gate matched 21 objects and eight diagnostics, with 47 link
steps repeated on objects produced by the actual Chrome Worker.

## Chrome and native resident compilation

The comparison used Chrome 158.0.8127.88, Clang 23.1.3, GCC 16.2.1
and one logical CPU of an Intel Core i7-10510U. The baseline is
`85473b7f`. The resident tests pass identical expanded source to both
compilers and retain one owned copy of each ELF object. Worker
instantiation and request delivery are outside the resident timer.
The cold test still measures a new Worker or native CLI process through
the first returned object.

In a prefix-phase probe, `core` took about 17.9 µs through the Wasm
compiler and 13.1 µs through the native compiler. Function bodies
accounted for 11.1 versus 7.5 µs. Lexing and declarations accounted
for 6.1 versus 5.1 µs together. The Chrome Worker CPU profile put 28%
of samples under expression parsing and 19% under instruction
emission on that input. Disassembly showed a 416-byte Wasm stack frame
in primary parsing, a 48-byte frame in the infix parser, and a
16-byte frame in unary parsing. Some of that storage was only needed
for floating constants, member paths, and folding bitwise constants.
The infix parser now has no Wasm stack frame, and ordinary name and
integer operands bypass the remaining primary parser frame. A flat
array initializer now computes its index limit once and reads a
single integer designator directly.

For the smallest input, the baseline Worker took about 2.3 µs per
iteration with per-object allocation and internal timing. The same
compiler alone took about 0.5 µs. The resident Worker now times the
whole group and copies each result into a reusable owned buffer,
matching the native resident runner. A regular compile request still
returns its own transferable object.

The 36-block `elf.py --identifier-lookup --object-lookup` replay
used the same revised Worker harness for both versions. All 15
objects matched byte for byte. The median improvement across inputs
was 5.7% native and 5.1% Chrome. Paired intervals favored the change
on all 15 native cases and 13 Chrome cases. The two remaining Chrome
intervals and the four cold intervals included parity.

| Input | Native baseline → revised (µs) | Chrome baseline → revised (µs) | Revised Chrome / native |
| --- | ---: | ---: | ---: |
| `other` | 0.49 → 0.48 | 0.56 → 0.55 | 1.17 |
| `token_words` | 4.38 → 4.16 | 5.26 → 5.00 | 1.20 |
| `core` | 15.05 → 14.15 | 18.46 → 17.35 | 1.23 |
| `stack` | 38.40 → 36.25 | 42.15 → 40.03 | 1.10 |
| `global_early` | 59.01 → 53.20 | 71.40 → 66.95 | 1.26 |
| `static_ascending` | 185.82 → 151.39 | 203.79 → 161.72 | 1.07 |

Revised Chrome/native ratios ranged from 1.06 to 1.26 over the measured
inputs. The native review also matched 576 preprocessor outputs, 139
diagnostics and 131 object/dependency pairs. The actual Chrome project
Worker produced all 21 SysV objects and executed 47 link steps with
them.

### Hosted release follow-up

The first hosted capacity implementation moved both entry points into
a shared compile function with a capacity argument. Against
`444b0262` that added a 3.6% median in the native resident check.
Keeping the ordinary entry as the compile body and changing its
capacity only around hosted calls recovered the difference in
a controlled native comparison.

The final hosted pass repeated all 15 byte-identical fixtures on
both hosts. Native time changed by -0.2% at the median and Chrome
by +0.7%. The largest measured increases were 2.2% on native
`keywords` and 3.7% on Chrome `peer`, about 0.14 µs and 0.04 µs.
Final resident Chrome/native ratios ranged from 1.08 to 1.29.
The hosted module has 75 initial WebAssembly pages and zero imports.

### Remaining Chrome CPU cost

A follow-up on `06439764` alternated resident GCC 16.2.1 and Chrome
158 on the same logical CPU. The compiler-only samples staged the
same source before timing and checked the complete ELF bytes afterward.
Hardware counters sampled the native process and the dedicated Worker
thread. Chrome retired 25% more instructions on `core` and 27% more
on `global_early`. The corresponding time ratios were 1.20 and 1.25.
The native Clang control took 11.94 and 63.86 µs on those inputs,
compared with 11.87 and 62.62 µs for native GCC.

Separate prefix measurements put 13.2 µs of the 13.9 µs
`global_early` gap in function bodies. The timed phase batches run
their inner loop inside Wasm. The Worker samples concentrated
in expression parsing, emission and `symbol_bucket`. The name
lookup candidates reduced time in some of the repeated-name controls
and increased it in other fixtures, including `stack` or
`function_late`.

With V8 in TurboFan-only mode, the `global_early` time ratio dropped
from 1.25 to 1.16 and the instruction ratio from 1.27 to 1.19.
The `core` instruction ratio dropped from 1.25 to 1.20. This
isolates sensitivity to V8's optimization tier and shows the
additional machine instructions even in the optimized control.
[V8 WebAssembly compilation pipeline](https://v8.dev/docs/wasm-compilation-pipeline)

The scanner follow-up matched all 218 Wasm function bodies preceding
the preprocessor entry points. The 15-fixture raw compile replay
matched every ELF. Its paired median time changes were -0.7% native
and -0.3% Chrome. Chrome's two ordered static-initializer controls
measured about 2% higher in that repeat.

### Retired-instruction attribution

The original `06439764` compiler reproduced 668,794 retired
instructions per `global_early` compile with GCC and 792,821 in
Chrome's TurboFan control. Chrome, Wasm, and native GCC used the
same input on the same logical CPU, with input and output copies
outside the timed compiler call. The probe checked the resulting
ELF bytes.

Hardware counters on the phase-prefix probe split the excess as
follows. The probe takes the difference between the cumulative
medians for the lex, declaration, function body, and ELF prefixes.
Its inner repetition loop is compiled into each host's code.

| Additional instructions per `global_early` compile | `06439764` TurboFan | `3d6c8997` TurboFan | `3d6c8997` default Chrome |
| --- | ---: | ---: | ---: |
| Lexing | 26,100 | 27,000 | 27,800 |
| File-scope declarations | 21,100 | 16,700 | 16,200 |
| Function bodies and local call patches | 58,200 | 80,400 | 115,100 |
| ELF serialization | 18,000 | 17,500 | 16,300 |

Precise retired-instruction samples for the original gap were
resolved against GCC symbols and V8's generated x86-64 bytes. The
largest estimated increases were 69,000 comparisons, branches
and conditional selections, 43,000 loads, and 19,600 stores.
Other instruction classes offset part of those increases. The
sampled instructions include the identifier classification loop in
`lex`, token and type checks in `statement` and `type_hint`, and
individual AST stores in the inlined expression parser. The
TurboFan profile of the current compiler also shows repeated
32-bit token-array address calculations and a larger body cost.
The function symbols can include inlined C callees. Phase deltas
come from the hardware counters, and opcode totals are sample
estimates. [V8 Linux profiling](https://v8.dev/docs/linux-perf)

The Wasm build now compares fixed-length spellings with bounded
integer loads. The expression parser also constructs a bare right
operand directly when an expression delimiter follows it. That
path uses the same name resolution and AST constructor, and it
accounts for both parser frames before skipping the recursive call.
The native CLI and resident benchmark executable matched
`3d6c8997` byte for byte.

The final comparison ran 18 paired blocks for each of 15 inputs
under default Chrome 158 and native GCC 16.2.1. Both hosts used
the same logical CPU, staged the input before timing, and checked
the ELF after timing. Chrome's median time reduction was 3.2% and
the median Chrome/native ratio moved from 1.18 to 1.14. The
`global_early` ratio moved from 1.32 to 1.25, with 5.6% fewer
retired instructions in Chrome. The native timing control differed
by 0.5% at the median. The separate full hosted comparison with
copies covered 19 zlib and inih units. Its median Chrome instruction
count fell by 0.5%, and both hosts' median time differences were
within 0.2%.

### Repeated file-scope object references

`global_early` declares 96 external objects and refers to one of them
257 times. Precise native samples on `b914b519` attributed 8.6% of
retired instructions to `symbol_bucket`. Matching a short spelling
directly avoids repeating its hash and bucket probe. The cache holds
256 entries and checks the entire 4- to 8-byte spelling with two
bounded word reads. The caller checks for local shadowing first.
Every other reference uses the same symbol index and visibility rules.
`elf.py --object-lookup` includes this input and its late-name control.

The hosted C17 build ran 18 paired resident blocks on the same logical
CPU with GCC 16.2.1 and default Chrome 158.0.8127.88. Input copies
were outside the compiler-only interval. Chrome checked the complete
output against the baseline ELF after each sample.

| `global_early` | Native | Default Chrome |
| --- | ---: | ---: |
| Median compile time, µs | 58.08 → 54.59 | 70.06 → 66.34 |
| Paired compile-time change | −7.1% | −6.8% |
| Retired instructions per compile | 668,595 → 617,141 | 808,427 → 737,736 |

The paired Chrome/native time ratio rounds to 1.23 in both builds.
The instruction excess fell from 20.9% to 19.5%. Across the 13 compiler
inputs, the median time change was −4.0% native and +0.5% Chrome.
Chrome took 5.0% longer on `core` and 3.7% longer on `stack` in this
run, with instruction increases of 0.9% and 1.7%.

Separately, preprocessing shares the lexer byte classification and
checks for `_Pragma` only on plausible spellings. In nine paired blocks
on five zlib and inih inputs, this change reduced preprocessing
instructions by 3.4% natively and 5.0% in Chrome at the median, against
the hosted C17 build before the scanner change. The final module uses
76 initial pages and has zero imports. The raw Worker gate verifies
the fixed buffer addresses and completes without memory growth.

The full hosted run used 13 paired blocks per translation unit and
included preprocessing, compilation and an owned object copy.
Against `b914b519`, median time across all 19 zlib and inih units fell
5.8% natively and 2.1% in default Chrome. Both inih units retired fewer
instructions on both hosts. The hosted regression also matched all
19 ELF objects and their dependencies across native and Chrome and
executed seven archive and link plans.
