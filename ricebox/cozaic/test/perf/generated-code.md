# Generated code

Cozaic compiles a library, GCC compiles a short driver, and the linked
program is timed as a whole process. Every program must print the same
output. The same sources are also built with GCC at `-O0`, `-O1` and `-O2`.

| Library and work of one run | Cozaic | GCC `-O0` | GCC `-O1` | GCC `-O2` |
| --- | ---: | ---: | ---: | ---: |
| zlib 1.3.1: compress and restore 2 MB, 8 times | 614 ms | 1,071 ms | 605 ms | 581 ms |
| Lua 5.4.7: calls, sort, strings, floating point | 243 ms | 332 ms | 207 ms | 188 ms |
| SQLite 3.46.0: 200,000 rows, index, joins, update | 800 ms | 962 ms | 674 ms | 631 ms |

| Library | Text, Cozaic | Text, `-O1` | Compile, Cozaic | Compile, `-O1` |
| --- | ---: | ---: | ---: | ---: |
| zlib, 15 units | 91,374 B | 76,901 B | 82 ms | 1,182 ms |
| Lua, 32 units | 198,149 B | 202,034 B | 184 ms | 3,059 ms |
| SQLite, 1 unit | 695,940 B | 762,531 B | 148 ms | 9,727 ms |

Each time is the fastest of seven rounds (five for SQLite) in which the
programs took turns, on a shared 4-CPU virtual machine at 2.1 GHz. Compile
times are one serial pass and include process start. Expect single runs to
vary by about a tenth.

## Cost of a lap

One call of each function in [`laps.c`](programs/laps.c), the fastest of
three. The first six do 67,108,864 laps (`nested`: 134,209,536 inner laps).

| Loop | Cozaic | GCC `-O1` | GCC `-O2` |
| --- | ---: | ---: | ---: |
| `sum`, `affine`, `count`, `cell` | under 0.001 ms | 10 to 28 ms | 5 to 21 ms |
| `nested`, a triangle | under 0.001 ms | 47.8 ms | 51.8 ms |
| `slice`, with a division no lap changes | 19.5 ms | 20.8 ms | 20.7 ms |
| `fill`, 32 MiB of bytes | 2.4 ms | 7.6 ms | 1.9 ms |
| `copy`, 32 MiB of words | 3.2 ms | 5.4 ms | 3.0 ms |
| `total`, reads 32 MiB | 2.9 ms | 3.3 ms | 3.2 ms |

At a sixteenth of the laps, the first two rows stay under 0.001 ms. `slice`
keeps all of its laps, because an exclusive or is no sum. Such loops are rare in the three libraries above: the
passes change fifteen loops there, fourteen of them copies or fills,
and the times of the libraries do not move.

```sh
"$out/large/cozaic" --target=x86_64-linux-musl -c ricebox/cozaic/test/perf/programs/laps.c -o "$out/laps.o"
cc -O1 ricebox/cozaic/test/perf/programs/laps-driver.c "$out/laps.o" -o "$out/laps" && "$out/laps"
```

## Libraries against `-O1`

Callgrind counts the instructions of one shorter run:

| Library | Cozaic before `known.c` | Cozaic | GCC `-O1` |
| --- | ---: | ---: | ---: |
| zlib | 487.8 M | 457.4 M | 427.6 M |
| Lua | 312.3 M | 296.8 M | 251.4 M |

Time follows less closely: a load that a register makes idle was often cheap.
The rest of the distance is mostly variables that do not fit in the registers of
a large function, and
expressions that two statements share: registers are reused only while they
happen to hold a value, and nothing is kept for a later use.

```sh
COZAIC_NATIVE_PROFILE=large sh ricebox/cozaic/build.sh "$out/large"
python3 ricebox/cozaic/test/perf/generated-code.py --cozaic "$out/large/cozaic" \
  --include "$musl/usr/include" --zlib "$zlib" --lua "$lua/src" --sqlite "$sqlite"
```
