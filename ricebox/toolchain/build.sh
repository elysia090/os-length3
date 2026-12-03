#!/bin/sh
# A unit of C, built: one C file (taking lib's headers), no C library, linked as a static PIE that has nothing
# to relocate (everything it addresses it addresses from where it runs), so the kernel maps it and it runs: no loader,
# no start files, nothing done before its first instruction but what it does itself. Hardened as every program of the
# root is (the stack protector, stack clash protection, locals zeroed; full RELRO, no executable stack), and checked to
# be all of that.
#
#   sh toolchain/build.sh UNIT.c OUT
#
# CC (cc) builds it; CFLAGS are added after its own.
#
# Compiled, then linked with no C library: a distribution's GCC (Alpine's) turns the stack protector off for a unit
# compiled freestanding or told there is no C library (-ffreestanding, -nostdlib), whose __stack_chk_fail it takes to be
# missing. sys.h has its own, so a unit is compiled as any is, its own memcpy and the rest not taken for the library's
# (-fno-builtin), and told there is none only as it is linked.
set -eu
[ "$#" -eq 2 ] || { echo "usage: sh toolchain/build.sh UNIT.c OUT" >&2; exit 2; }
src=$1 out=$2
name=$(basename "$src" .c)
o=$(mktemp -d)
trap 'rm -rf "$o"' EXIT
"${CC:-cc}" -std=gnu17 -O2 -fno-builtin -fpie \
  -fstack-protector-strong -fstack-clash-protection -ftrivial-auto-var-init=zero \
  -mstack-protector-guard=global -fno-asynchronous-unwind-tables -fno-unwind-tables -fno-tree-loop-distribute-patterns \
  -ffunction-sections -fdata-sections -Wall -Wextra -Werror ${CFLAGS:-} \
  -c -o "$o/$name.o" "$src"
"${CC:-cc}" -nostdlib -static-pie -Wl,-z,relro,-z,now,-z,noexecstack,--gc-sections,--build-id=none -o "$out" "$o/$name.o"
bad() { echo "$name: $*" >&2; exit 1; }
check_report() {
  finding=$(awk "$1" "$2")
  [ -z "$finding" ] || bad "$finding"
}
# Do not pipe the inspector into awk: under POSIX sh, a partial report
# followed by an inspector failure must not look like a successful check.
objdump -d "$out" > "$o/disassembly"
check_report '
  /call.*<__stack_chk_fail>/ { protector = 1 }
  /%fs:/ { tls = 1 }
  END {
    if (!protector) print "no stack protector"
    else if (tls) print "a read of thread-local storage"
  }' "$o/disassembly"

readelf -hlrdsW "$out" > "$o/headers"
check_report '
  /Type: *DYN/ { pie = 1 }
  /There are no relocations in this file/ { no_reloc = 1 }
  /INTERP/ { loader = 1 }
  /[(]NEEDED[)]/ { library = 1 }
  /GNU_RELRO/ { relro = 1 }
  /BIND_NOW|FLAGS_1.*NOW/ { now = 1 }
  (previous_stack || /GNU_STACK/) && /RWE/ { exec_stack = 1 }
  { previous_stack = /GNU_STACK/ }
  $7 == "UND" && $8 != "" { undefined = 1 }
  END {
    if (!pie) print "not position-independent"
    else if (!no_reloc) print "something to relocate"
    else if (loader) print "asks for a loader"
    else if (library) print "needs a library"
    else if (!relro || !now) print "not full RELRO"
    else if (exec_stack) print "an executable stack"
    else if (undefined) print "something left undefined"
  }' "$o/headers"
