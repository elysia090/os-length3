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

The rest of the distance to `-O1` is mostly variables that do not fit in the
registers of a large function, and address arithmetic repeated within one
statement: Cozaic has no pass that shares common subexpressions.

```sh
COZAIC_NATIVE_PROFILE=large sh ricebox/cozaic/build.sh "$out/large"
python3 ricebox/cozaic/test/perf/generated-code.py --cozaic "$out/large/cozaic" \
  --include "$musl/usr/include" --zlib "$zlib" --lua "$lua/src" --sqlite "$sqlite"
```
