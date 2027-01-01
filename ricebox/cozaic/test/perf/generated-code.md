# Generated code

Cozaic compiles a library, GCC compiles a short driver, and the linked
program is timed as a whole process. Every program must print the same
output. The same sources are also built with GCC at `-O0`, `-O1` and `-O2`.

| Library and work of one run | Cozaic | GCC `-O0` | GCC `-O1` | GCC `-O2` |
| --- | ---: | ---: | ---: | ---: |
| zlib 1.3.1: compress and restore 2 MB, 8 times | 642 ms | 1,190 ms | 640 ms | 604 ms |
| Lua 5.4.7: calls, sort, strings, floating point | 258 ms | 377 ms | 235 ms | 222 ms |
| SQLite 3.46.0: 200,000 rows, index, joins, update | 937 ms | 1,168 ms | 802 ms | 800 ms |

| Library | Text, Cozaic | Text, `-O1` | Compile, Cozaic | Compile, `-O1` |
| --- | ---: | ---: | ---: | ---: |
| zlib, 15 units | 88,910 B | 76,901 B | 61 ms | 1,387 ms |
| Lua, 32 units | 188,584 B | 202,034 B | 168 ms | 3,890 ms |
| SQLite, 1 unit | 673,681 B | 762,531 B | 173 ms | 12,689 ms |

Each time is the fastest of seven rounds (five for SQLite) in which the
programs took turns, on a shared 4-CPU virtual machine at 2.1 GHz. Compile
times are one serial pass and include process start: 1.9 ms for a unit of one
line. They grow with the unit, not faster: twice the functions, statements,
branches, loops or cases take at most twice the time. Expect single runs to
vary by about a tenth.

## Cost of a lap

One call of each function in [`laps.c`](programs/laps.c), the fastest of
three. The first two rows do 67,108,864 laps each, but `nested` 134,209,536
inner laps and `deep` 64,684,950.

| Loop | Cozaic | GCC `-O1` | GCC `-O2` |
| --- | ---: | ---: | ---: |
| `sum`, `affine`, `count`, `cell`, `powers` (fourth powers), `slice` (exclusive or) | under 0.001 ms | 11 to 49 ms | 10 to 43 ms |
| `nested`, two loops; `deep`, four loops | under 0.001 ms | 54 and 26 ms | 63 and 28 ms |
| `fill`, 32 MiB of bytes | 4.5 ms | 7.8 ms | 3.9 ms |
| `copy`, 32 MiB of words | 5.9 ms | 6.9 ms | 6.1 ms |
| `total`, reads 32 MiB | 8.2 ms | 7.3 ms | 7.2 ms |

At a sixteenth of the laps, the first two rows stay under 0.001 ms. Such loops
are rare in the three libraries above, and the times of the libraries do not
move.

```sh
"$out/large/cozaic" --target=x86_64-linux-musl -c ricebox/cozaic/test/perf/programs/laps.c -o "$out/laps.o"
cc -O1 ricebox/cozaic/test/perf/programs/laps-driver.c "$out/laps.o" -o "$out/laps" && "$out/laps"
```

## Libraries against `-O1`

Callgrind counts the instructions of one shorter run:

| Library | Cozaic before `ranges.c` | Cozaic | GCC `-O1` | GCC `-O1 -fno-inline` |
| --- | ---: | ---: | ---: | ---: |
| zlib | 457.4 M | 450.1 M | 427.6 M | 427.7 M |
| Lua | 296.8 M | 266.4 M | 251.3 M | 253.0 M |
| SQLite | 5,496 M | 4,952 M | 4,686 M | 4,804 M |

Time follows less closely: a load that a register makes idle was often cheap.
Cozaic does not inline, which is 44% of what remains for SQLite. Expressions
that two statements share are not the cause: without its passes on the tree that
reuse them, GCC's counts move by -0.8% (SQLite), -0.5% (Lua) and +1.9% (zlib);
its later pass on instructions stayed on.

```sh
COZAIC_NATIVE_PROFILE=large sh ricebox/cozaic/build.sh "$out/large"
python3 ricebox/cozaic/test/perf/generated-code.py --cozaic "$out/large/cozaic" \
  --include "$musl/usr/include" --zlib "$zlib" --lua "$lua/src" --sqlite "$sqlite"
```
