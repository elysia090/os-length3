# Native compilation of upstream projects

These are **source to x86-64 ELF object** times, not generated program
execution times, full link times, or browser/native ratios. The measured
sections run each compiler in a fresh local process for each original
translation unit, with warm filesystem cache, serial builds and a common
musl 1.2.6 header set. Process startup, preprocessing and object publication
are inside the clock. Linking, archiving and execution are outside it.
Parallel build speed is not measured. Each experiment fixes an
i7-10510U logical CPU or physical core and interleaves the tested compiler
order. The experiments are separate and should not be used to compute
ratios across rows. The general compiler controls are `-O0`; frontend
capability and generated code quality do not follow from these times.

A row marked **candidate** is not a claim about the unchanged
`bca87ae20891007868d906ea04ac8e4b45feeb57` compiler. A project with
a rejected translation unit has no complete Cozaic project time.

## Projects and coverage

Times are elapsed medians in milliseconds.

| Source | Timed coverage | Cozaic | GCC | Clang |
| --- | --- | ---: | ---: | ---: |
| Lua 5.4.9 | All 34 POSIX C TUs, native wide capacity candidate, 18 blocks | 181.73 | 2,223.35 | 1,698.50 |
| zlib 1.4 | All 15 static library C TUs, ELF visibility candidate, 24 blocks | 121.25 | 1,823.07 | 1,097.67 |
| musl 1.2.6 | Eight unmodified C TUs only, hosted visibility/include-options candidate, 24 blocks | 22.55 | 273.05 | 273.46 |
| Redis 7.2.11 | Five original C TUs; per-unit figures below | — | — | — |
| SQLite 3.54.1 | One original amalgamation, native large **feasibility build**, 6 balanced orders | 92.51 | 4,781.50 | 1,498.39 |
| Cozaic | All 5 native compiler TUs; wide seed, 40 blocks | 37.86 | 2,058.03 | 730.78 |
| Cozaic | Same source with the self-hosted Stage 2 compiler, same blocks | 140.69 | 2,058.03 | 730.78 |

For zlib, p95 was 142.38 / 2,067.46 / 1,283.04 ms (Cozaic / GCC /
Clang); for musl it was 31.11 / 371.24 / 359.02 ms. Lua used GCC
16.2.1 and Clang 23.1.3; the zlib and musl controls used pinned GCC
16.2.0 and Clang 23.1.3. The pre-release Cozaic binaries are identified
below. Repeat with the same documented language/target settings
rather than comparing builds with different optimization goals.

### Lua 5.4.9

Use the upstream [Lua release archive](https://www.lua.org/ftp/)
(SHA-256 `2335b6c582a52654f94612bf10d2f4672805d05329aa6568b1d8cd9e5c6fb8e6`).
Use the POSIX target's C source list and `LUA_USE_POSIX`, retaining the
upstream `LUA_COMPAT_5_3` definition. Measure the entire serial list,
including source for `lua` and `luac`, not just an arithmetic TU.
The measured wide compiler binary's SHA-256 begins `264ba36dcb10`.
The compact base produced 24 of 34 objects; the remaining files
rejected function-signature or source-location table capacity.
Independently archive and statically link the objects with GNU tools
and run both executables. The Lua bytecode/UTF-8/GC/coroutine/integer
oracles passed. The unmodified official Lua test suite hit the same
musl locale issue on all three compilers; it is not a claim of a full
suite pass.

### zlib 1.4

Use upstream [zlib](https://zlib.net/) and `./configure --static`. Take
the union of `OBJZ` and `OBJG` from the resulting Makefile. Retain
`-D_LARGEFILE64_SOURCE=1 -DHAVE_HIDDEN` from configuration; the measured
Cozaic candidate handles hidden symbol visibility rather than omitting
the flag (binary SHA-256 prefix `ab86b449`). For each TU compile using
the same generated `zconf.h` and pinned target headers. Validate with
the upstream `example`, `example64`, and a `minigzip` round trip
against an independently linked archive. The compressed files and the
set of 15 hidden symbol definitions matched the controls. This measures
one complete configured **library**, not the time to build those tests.

### musl 1.2.6

Use [musl 1.2.6](https://musl.libc.org/releases/), `./configure
--disable-shared`, and the resulting x86-64 generated headers. The
eight measured unmodified functions are `memcmp`, `strcmp`, `strncmp`,
`strcspn`, `strspn`, `bsearch`, `div` and `lldiv`. Stage the
same seven musl include roots in order using explicit `-I` and
`-nostdinc`; measure a hosted C17 control, not stock whole-musl mode.
The Cozaic binary SHA-256 begins `c62ccc85`. Link its eight replacement
objects with an independent musl GCC driver, then run the same observable
function tests. Stock `libc.a` was not built entirely by Cozaic.

### Redis 7.2.11

Use [Redis 7.2.11](https://github.com/redis/redis/tree/7.2.11), release
archive SHA-256 `2f9886eca68d30114ad6a01da65631f8007d802fd3e6c9fac711251e6390323d`.
Use the upstream Linux make configuration with libc allocator, no debug,
no LTO and `-O0`. Preserve the actual source, `REDIS_STATIC` setting
and dependencies. The Cozaic timing adapter ran from an explicit
project root; this is not an unmodified whole-Redis Make invocation.
Five TUs have matching ordered dependency paths and header hashes and
passed a mixed-toolchain static-link oracle with the tested object as
the Cozaic contribution. The compiler emits the Make dependency file
inside the measured interval. 135 counterbalanced samples per TU.

| TU | Cozaic variant | Cozaic | GCC | Clang | TinyCC |
| --- | --- | ---: | ---: | ---: | ---: |
| `sha256.c` | bca87ae | 2.955 | 37.461 | 37.246 | 2.888 |
| `siphash.c` | bca87ae | 2.970 | 34.224 | 36.947 | 2.837 |
| `adlist.c` | GNU function-hint candidate | 2.397 | 43.043 | 37.693 | 2.347 |
| `sha1.c` | GNU function-hint candidate | 5.447 | 68.045 | 70.720 | 4.394 |
| `rax.c` | GNU function-hint candidate | 6.202 | 173.880 | 96.623 | 5.315 |

The candidate binary SHA-256 begins `c12183d67674`; TinyCC is
mob `79ba990875c3c316f8cd06672896063e38f40887`. Some objects need the
compiler's normal runtime at link time, outside the clock. Whole Redis
still needs driver and language support; in particular, object layout
attributes are not ignorable hints. For some TUs Cozaic's emitted code
is considerably larger than the controls; this is not a runtime
performance comparison.

### SQLite 3.54.1

Use the official [SQLite amalgamation](https://sqlite.org/download.html),
archive SHA3-256 `92281c86e2957f9b9305890f9ac04204caa7b677cc868dc326d942689df28e30`.
Compile the original 9,582,521-byte `sqlite3.c` as one unit, never a
substitution of a smaller program or pre-split source. The amalgamation's
SHA-256 is `0c657666d819f261cc4007526ad57e1669de9949df7a8ea847aa284a2bf0ee52`.

This timing used a **native large feasibility compiler**, not the released
compact or wide compiler. It retains the same compilation pipeline and
uses explicit larger scratch capacity for expanded text, source locations,
tokens, types, staged code and the output object. The C17 correction it
needed was ordered comparison of compatible qualified `void *` pairs.
No SQLite options were added to bypass an unsupported source path. Use
`--target=x86_64-linux-musl -I. --sysroot sysroot` for Cozaic; the
ordinary GCC 16.2.0 and Clang 23.1.3 controls use `-std=c17 -O0 -I.`
with the same pinned musl 1.2.6 headers. All arms write both the object and
the dependency file (`-c sqlite3.c -MD -o sqlite3.o`). The seed compiler for
the feasibility binary was GCC 16.2.1 at `-O2`.

Pin one logical CPU (CPU 1 on the i7-10510U test host). With a warm file
cache and output on tmpfs, first build, independently link against static
musl, and run a reference SQL test for each compiler. The test exercises
prepared bind and readout, WAL, a trigger, rollback, integrity checking
and a file reopen; both output and persistent database bytes match the
GCC reference. Time the six distinct compiler orders only after these
checks, in fresh processes, and compare the emitted object and depfile
hashes against each arm's initial build. The compile clock excludes the
link and test runs. Times below are milliseconds, in execution order:

| Order | Cozaic | GCC | Clang |
| --- | ---: | ---: | ---: |
| Cozaic, Clang, GCC | 94.239 | 4,776.484 | 1,494.771 |
| Clang, GCC, Cozaic | 91.196 | 4,741.120 | 1,496.994 |
| Cozaic, GCC, Clang | 92.085 | 4,798.582 | 1,524.272 |
| GCC, Cozaic, Clang | 92.930 | 4,786.513 | 1,511.996 |
| GCC, Clang, Cozaic | 94.531 | 4,769.341 | 1,499.786 |
| Clang, Cozaic, GCC | 91.490 | 4,786.607 | 1,493.510 |

Paired median ratios were 51.75× versus GCC and 16.30× versus Clang
(median of per-block reference time divided by Cozaic time). Cozaic
emitted a 2,449,480-byte object versus 1,589,488 and 1,599,456 bytes from
GCC and Clang. This is not a generated-code speed or size win, a claim
about complete SQLite test-suite coverage, or a browser benchmark.
The measured Cozaic executable SHA-256 was
`18dabe1b8e3e1f227aaec0b02fb02e761ab43d88cb4b32d39892f6b7f1480e85`.
The regular builds do not reproduce this result until their large-input
configuration is available and independently retimed.

### Cozaic

Use the five native implementation TUs in
[`native-bootstrap.py`](../abi/native-bootstrap.py) and build the explicit
wide native seed. The tested source is the self-host implementation
candidate against bca87ae, with ordinary `.bss` support. Link every
compiler separately against the same pinned musl startup and runtime files
and make it compile and run the late-position and atomic helpers before
timing. The measured input list is identical for all four arms. Do not
include GCC's one-time creation of the seed, linking, or the atomics
compatibility checks inside the compiler timing.

The seed uses the normal optimized production build. Stage 2 was
generated by Cozaic itself, and represents a different execution cost
even though it returns the same objects for the timed inputs. The
measured p95 was 48.79 / 190.99 / 3,940.24 / 1,111.62 ms (seed / Stage 2 /
GCC / Clang). The measured Stage 2 executable SHA-256 was
`32a3f105124e52697a186d9cf878d82348cd2f79cce535a36728ca707b5434fd`.
The unchanged default compiler is not substituted for a wide one.
