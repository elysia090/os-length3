#!/bin/sh
# Build the kernel of an interactive machine from the pinned upstream source.
#   sh linux/build-session.sh OUTPUT [SOURCE.tar.xz]
# Needs a native x86-64 compiler, make, flex, bison, bc, xz and libelf's headers.
set -eu
version=6.12.117
sum=74e99aa5e60e242e0a165fed8cb2ea0d054bf7a401f01861d403d75733456613
[ "$#" -ge 1 ] || { echo 'usage: build-session.sh OUTPUT [SOURCE.tar.xz]' >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd -P)
mkdir -p "$(dirname "$1")"
out=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
work=$(mktemp -d "$out.build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
archive=${2:-$work/linux.tar.xz}
[ "$#" -ge 2 ] || curl -fsSL --retry 4 --retry-all-errors \
  "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$version.tar.xz" -o "$archive"
printf '%s  %s\n' "$sum" "$archive" | sha256sum --check --strict >&2
tar -xf "$archive" -C "$work"
cd "$work/linux-$version"
KBUILD_OUTPUT="$work/objects" JOBS="${JOBS:-$(getconf _NPROCESSORS_ONLN)}" sh "$here/session.sh" >&2
objcopy --strip-all "$work/objects/vmlinux" "$work/vmlinux"
mv "$work/vmlinux" "$out"
