#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
    echo "usage: run.sh COZAIC_CLI_OR_EXISTING_AGGREGATE_OBJECT" >&2
    exit 2
fi
case "$1" in /*) input="$1";; *) input="$PWD/$1";; esac
cc=${CC:-cc}
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
case "$input" in
    *.o) obj="$input";;
    *)
        obj="$temp/aggregate.o"
        "$input" -c "$base/aggregate.c" -o "$obj"
        for invalid in "$base"/negative/*.c; do
            printf 'retained\n' > "$temp/old.o"
            if "$input" -c "$invalid" -o "$temp/old.o" 2> "$temp/diagnostic"; then
                echo "unexpectedly compiled $invalid" >&2
                exit 1
            fi
            grep -q 'error:' "$temp/diagnostic"
            grep -qx retained "$temp/old.o"
        done
        ;;
esac
"$cc" -std=c17 -O2 -fsanitize=undefined -fno-sanitize-recover=all \
    "$base/oracle.c" "$base/stack-probe.S" "$obj" -o "$temp/mixed"
"$temp/mixed"
