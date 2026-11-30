# Prepared GCC worker fragment fusion

A bounded experiment in removing browser-side work **outside GCC**. Both arms
execute the pinned GCC 16.2.0 driver, cc1 and GNU as from the
[0.6.5 Linux release](https://github.com/elysia090/os-length3/releases/tag/os-length3-linux-v0.6.5)
on the same 104-byte C input, `peer.c`. Only the serialization of already prepared
late Wasm changes, not the guest ELF, flags, worker, loader or ABI.

| Chrome 142.0.7444.59, same machine, one command per fresh browser | Control | Fused |
| --- | ---: | ---: |
| Additional Wasm modules for parent, gcc, cc1 and as | 687 | 4 |
| Modules compiled during preparation, including initial images and helpers | 694 | 11 |
| Worker Instance constructions, including initial images and helpers | 728 | 16 |
| Worker Instance constructions for additional code only | 718 | 6 |
| Prepared request to object return, median of 7 per arm | 1,318.20 ms | 1,248.21 ms (−5.31%) |
| Loader start to SHA-verified object, median of 4 per arm | 5,837.20 ms | 5,226.65 ms (−10.46%) |

[Per-trial observations](evidence/measurements.json) follow the measured order.
C denotes the preceding compact, prepared-only path; it is not the older
online translator path. N denotes the fused path. The preparation-inclusive
metric is measured by one clock from the start of fetching to verifying the
returned object. It does not include browser/OS startup or navigation, and
the host filesystem cache was not flushed. Trials were serial, with localhost
delivery. Prepared times overlap (fused wins 5/7 pairs); all four
preparation-inclusive pairs were faster. These are observations, not estimates
of a universal wall-time bound.

The [independent checkout rerun](evidence/recheck.json) reproduced all object
hashes, refusal behavior and instance counts. Its prepared median was 1,649.56 →
1,627.97 ms (−1.31%); preparation-inclusive median was 6,556.81 → 6,612.77 ms
(+0.85%). The structural count reduction held; cold wall time did not reliably
improve.

Each result is a 1,344-byte relocatable object. Its SHA-256 matches the native
run of the same GCC with `-O2 -std=c17 -frandom-seed=why-same-gcc -c`:
`03383876076b673b555043f98f27d16c2e24e2f7f078d22113eda2fb2a40a04a`.
This experiment does not remeasure native execution. Positive worker requests
read no raw ELF, compile no incoming Wasm bytes, translate nothing, fetch
nothing, and call no JS `table.get`, `table.set` or `table.grow`. With the actual
assembler ELF present but its prepared image withheld, the same worker refuses
it with `ENOEXEC` (8) and publishes no object. No legacy route is installed in
this worker.

## Substitution and bound

All carriers of a given executable have identical type and import sections,
including 13 imported functions. A carrier has no start, private store,
exports, data, or observable first-class function references in this corpus.
For old carrier j, let `B_j = sum(n_t for t < j)`, where `n_t` counts its
predecessor's defined functions. Substitute function index `i` by `i` for imports
(`i < 13`) and by `i + B_j` for local definitions and their references. The latter
ranges are disjoint and maintain order. Local declarations and non-reference
opcodes and immediates are preserved, not re-encoded. For example, in cc1 with
`B_j = 7`, bytes `10 0d` (call 13) become `10 14` (call 20). For `B_j = 11`
the tail call `12 10` becomes `12 1b`. Re-encoding adjusts the body size if an
index needs a wider LEB.

An old active table element at absolute slot `b + B_j + k` must still refer
to `13 + B_j + k` in the fused module. Because the ranges are contiguous, the
union is one element vector at `b`. For cc1, `b = 88525`, the length is 1992,
and the exclusive end is 90517, unchanged. The encoded first-element prefix
`01 02 00 41 cd b3 05 0b 00 07` becomes
`01 02 00 41 cd b3 05 0b 00 c8 0f`. The original slot/PC order, meaning of all
`sods.starts` and `sods.entries` bytes (including last-writer wins), and function
names are preserved. There are no callbacks before the complete set of active
elements is written to the pre-sized table. Indirect dispatch through that
table is unchanged.

If the initial module remains separate and the graph of late functions is
nonempty and independently defined, some module must be instantiated to
provide those function references. One late carrier and one active element
initialize precisely the needed target interval, attaining that **carrier
count bound under these assumptions**. Parent and gcc each instantiate twice
with different environments in the observed invocation, so the measured
late-instance count is 2 + 2 + 1 + 1 = 6. Absorbing late code into the initial
module, or changing the execution graph, is a different optimization; neither
16 instances nor the measured milliseconds are a general lower bound.

The transform refuses unexpected carrier sections and import/type differences.
An independent verifier checks the output against the original modules,
including metadata, all 2,454 function bodies and 1,468,323 instructions.
Only 6,509 call or return-call references were renumbered; the other 1,461,814
instructions are byte-identical. See [the binary audit](evidence/verification.json)
and [encoded examples](evidence/substitution.json).

## Reproduce

The reproducer takes the preceding compact replay fixture as an external,
SHA-pinned input.
The Sods source tree used to prepare the fixture is byte-identical to the
`ricebox/sods` subtree on reviewed upstream `aca9c86e840f` (the tree hash is in
[fixture.json](fixture.json)). The measured worker is a specialized build of
that source, not the upstream product entry point. It does **not** require redistributed GCC, a prebuilt binary
from this repository, the production environment, or a product build.

1. From the preceding **pinned-gcc-prepared-only** and **gcc-prepared-module-handoff**
   reproductions, prepare the compact fixture. The exact compact
   `assets/peer.fragments.json` SHA-256 is
   `bc45617949acc2a30e862383976292a1f23ecd309a9b17aa7350f719886989ec`.
   If starting from the preceding handoff fixture, use
   `bash predecessor/from-handoff.sh /path/to/handoff /path/to/empty-compact`.
   This reconstructs the control's direct active elements and exact table
   capacity in a separate directory. The fixture's worker and loader are
   checked by digest before either arm runs. The pinned ELF and semantic AOT
   descriptor hashes are in [fixture.json](fixture.json). Regenerated diagnostic
   timings are not part of the semantic identity. No toolchain assets are checked in.
2. Use Python 3, Bash, Node, Playwright, a Chrome executable, curl, flock,
   and Rust/Cargo capable of building the locked wasmparser/wasm-encoder
   0.263.0 dependencies. Use Cargo's source replacement and offline mode if
   the locked dependencies are available locally.
3. From this directory:

       BASELINE=/path/to/compact CHROME=/path/to/chrome \
         PLAYWRIGHT=/path/to/playwright bash reproduce.sh

   The script generates candidate artifacts, verifies the emitted Wasm
   body-by-body without invoking the transformer, and exercises the same
   browser fixture entry point for both arms, including the negative. Raw
   replay logs remain local under `runs/`. `PERF_LOCK` can share a lock with
   other runs on the same machine. In an isolated container where Chrome cannot
   launch its own sandbox, set `CHROME_NO_SANDBOX=1` for this local replay only.
   The report is written to `summary.new.json`.
   To check the recorded observations alone, use `python3 summarize.py`.

## Why this does not switch production

The current Ricebox deployment builds whole-image AOT via
[`build/aot-cache.ts`](../../../ricebox/distribution/build/aot-cache.ts).
[`runtime/deployed-code.ts`](../../../ricebox/distribution/runtime/deployed-code.ts)
compiles it with no addon fragments (`more: []`). This experiment deliberately
uses a separate initial image plus late code collected for a locked invocation.
Deployed whole-image AOT is therefore not currently paying the 628-instantiation
cost measured here, and does not feed this artifact format. The public
[`Image.more` / `Task.attach` route](../../../ricebox/sods/runtime/linux/process.ts)
also handles live misses and existing stored translations, including configurations
that are not the unshared fixture. Deleting those paths here would discard
support not covered by the experiment. To replace an actual product route,
first make the deployment builder and worker agree on the pinned artifact
format and closure without a fallback, then check arbitrary supported inputs,
including C++, cold/warm startup, shared memory where supported, and missing
or incompatible artifacts through the product entry point. No product code is
changed by this proof.
