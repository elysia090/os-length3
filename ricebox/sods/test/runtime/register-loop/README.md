# Counted integer loops

This regression starts at the real x86 decoder and graph planner, then runs
their emitted WebAssembly in Node. It covers a loop with eight adjacent
64-bit register operations and a conditional branch back to the first. A
separate case replaces its first operand with a memory read.

- Portable: `cargo test --frozen --offline --lib tier::register_loop:: -- --nocapture`
  from the crate. This uses Rust and Node, not a native assembler.
- Live native oracle, required for Linux x86-64 acceptance:
  `sh test/runtime/register-loop/check.sh native-linux`. It needs GNU `as`, `ld` and
  `objcopy` and permission to execute a local binary. A missing requirement
  is an error, not a skipped success. On other systems the portable result
  does not claim a live Linux comparison.

For each of the 16 branch conditions, ten seeds exercise both directions.
Their ten taken/fallthrough decisions must form 16 distinct signatures, so
substituting another condition cannot pass. In particular the unsigned carry
and signed result differ in both directions when comparing 0 and UINT64_MAX.
For every budget from 0 to 28 compare the 16 integer registers, RIP, RFLAGS,
last completed RIP, and retired count. A legal frame with a nonzero previous
RIP survives a zero budget untouched. Checking the actual code before the
first frame load also excludes hidden reads. The memory case has nine budget checks and a
direct branch to the header. Its guarded eight-byte read runs once per
entered lap. A rejected read leaves through the same exit as its budget cut.

The portable digests come from the real CPU, not from the translator. The
observer checks the same digests with LF and CRLF record delimiters. For each
case, hash the 160-byte little-endian observations in seed order, then budget
order. `node test/runtime/register-loop/native.mjs --print-digests` reproduces them
from `oracle.s` alone. The native mode also checks that GNU as emitted the
same guest bytes and compares each individual state before comparing digests.
This tests one generated region, not compiler throughput, process startup, or
the public package and host-stop behavior.

The flag-publication check feeds six more pure-register loops through the same decoder
and emitter. Some end in INC/DEC and carry a prior comparison or arithmetic result
across the loop edge. Every grant is run on the unchanged module and on a test-only
copy with two Wasm instruction counters; both must match an independent eager
arithmetic result and a complete linear-memory image with untouched-byte canaries.
The counters distinguish actual parity calculations from assignments to the combined
flags local. They are not a wall-time benchmark or part of the installed compiler.
