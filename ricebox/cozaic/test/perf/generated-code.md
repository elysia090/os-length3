# Generated code

Cozaic compiles a library, GCC compiles a short driver, and the linked
program is timed as a whole process. Every program must print the same
output. The same sources are also built with GCC at `-O0`, `-O1` and `-O2`.

| Library and work of one run | Cozaic | GCC `-O0` | GCC `-O1` | GCC `-O2` |
| --- | ---: | ---: | ---: | ---: |
| zlib 1.3.1: compress and restore 2 MB, 8 times | 666 ms | 1,124 ms | 553 ms | 541 ms |
| Lua 5.4.7: calls, sort, strings, floating point | 246 ms | 323 ms | 209 ms | 193 ms |
| SQLite 3.46.0: 200,000 rows, index, joins, update | 815 ms | 894 ms | 661 ms | 622 ms |

| Library | Text, Cozaic | Text, `-O1` | Compile, Cozaic | Compile, `-O1` |
| --- | ---: | ---: | ---: | ---: |
| zlib, 15 units | 93,758 B | 76,901 B | 66 ms | 1,115 ms |
| Lua, 32 units | 210,954 B | 202,034 B | 175 ms | 3,308 ms |
| SQLite, 1 unit | 729,633 B | 762,531 B | 108 ms | 9,578 ms |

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
| `nested`, a triangle | 0.018 ms | 47.8 ms | 51.8 ms |
| `slice`, with a division no lap changes | 17.7 ms | 20.8 ms | 20.7 ms |
| `fill`, 32 MiB of bytes | 1.7 ms | 7.6 ms | 1.9 ms |
| `copy`, 32 MiB of words | 2.8 ms | 5.4 ms | 3.0 ms |
| `total`, reads 32 MiB | 2.6 ms | 3.3 ms | 3.2 ms |

At a sixteenth of the laps, the first row stays under 0.001 ms. `nested` keeps
one lap for each lap of its outer loop, and `slice` all of its laps, because an
exclusive or is no sum. Such loops are rare in the three libraries above: the
passes change sixteen loops there, fourteen of them copies or fills,
and the times of the libraries do not move.

```sh
"$out/large/cozaic" --target=x86_64-linux-musl -c ricebox/cozaic/test/perf/programs/laps.c -o "$out/laps.o"
cc -O1 ricebox/cozaic/test/perf/programs/laps-driver.c "$out/laps.o" -o "$out/laps" && "$out/laps"
```

## Libraries against `-O1`

The rest of the distance to `-O1` is mostly variables that do not fit in the
registers of a large function, and address arithmetic repeated within one
statement: Cozaic has no pass that shares common subexpressions.

```sh
COZAIC_NATIVE_PROFILE=large sh ricebox/cozaic/build.sh "$out/large"
python3 ricebox/cozaic/test/perf/generated-code.py --cozaic "$out/large/cozaic" \
  --include "$musl/usr/include" --zlib "$zlib" --lua "$lua/src" --sqlite "$sqlite"
```
