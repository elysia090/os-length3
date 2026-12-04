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
actual production compiler in both hosts and the unchanged repository `test/browser/raw_compiler_worker.js`.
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
cc -std=c11 -O2 -Wall -Wextra -Werror ../abi/elf_section_headers.c -o /tmp/cozaic-shdr-check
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
