# you (z): the places a person has been, and back to one by a part of its name: what the Prompt's shell learns at
# every cd and z finds a place by (/etc/length3/shrc). Made from this repository's own source (you/zoxide/zoxide.c, a
# unit of C with no C library, on lib's three headers, its own checks beside it): a program of a few
# pages that starts, does five calls, and ends.
version=8
# ripgrep: what you's regular expressions, and its rg, are checked against (Rust's regex crate, as ripgrep runs it).
needs="ripgrep"
inputs="../toolchain/word.h ../toolchain/sys.h ../toolchain/io.h ../toolchain/arena.h ../toolchain/build.sh ../you/zoxide/zoxide.c ../you/rg/rg.c
  ../you/rg/re/automaton.h ../you/rg/re/class.h ../you/rg/re/unicode.h ../you/rg/re/uppercase.h ../you/rg/re/parse.h
  ../you/rg/re/literal.h ../you/rg/re/reverse.h ../you/rg/re/word.h ../you/rg/re/find.h ../you/rg/re/pike.h
  ../you/rg/re/dfa.h ../you/rg/re/grep.h ../you/rg/options.h ../you/rg/ignore.h ../you/rg/wide.h ../you/rg/print.h
  ../you/rg/types.h ../you/zoxide/test.sh ../you/zoxide/stress.sh ../you/rg/test/regex.sh
  ../you/rg/test/regex-corpus.txt ../you/rg/test/regex-patterns.txt ../you/rg/test/rg.sh ../you/rg/test/smart-case.sh ../you/rg/test/byte-mode.sh"
build() {
  mkdir -p "$dest/usr/bin"
  sh "$here/../toolchain/build.sh" "$here/../you/zoxide/zoxide.c" "$dest/usr/bin/you"
}
# Its checks, then what goes wrong: learners killed while the file is remade, a full disk, garbage, its limits, time.
check() {
  sh "$here/../you/zoxide/test.sh" "$dest/usr/bin/you"
  sh "$here/../you/zoxide/stress.sh" "$dest/usr/bin/you"
  sh "$here/../you/rg/test/regex.sh" "$deps/usr/bin/rg"
  # Its rg (you/rg/rg.c), what it prints and how it ends, against ripgrep's; built here, not yet in the root.
  mkdir -p you-rg
  sh "$here/../toolchain/build.sh" "$here/../you/rg/rg.c" you-rg/rg
  sh "$here/../you/rg/test/smart-case.sh" "$deps/usr/bin/rg" "$PWD/you-rg/rg"
  sh "$here/../you/rg/test/byte-mode.sh" "$deps/usr/bin/rg" "$PWD/you-rg/rg"
  sh "$here/../you/rg/test/rg.sh" "$deps/usr/bin/rg" "$PWD/you-rg/rg"
}
