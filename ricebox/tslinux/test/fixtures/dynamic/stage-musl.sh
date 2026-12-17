#!/bin/sh
# Reproduce the existing three original files from the pinned upstream release
# and the checked-in C sources. Does not download, use a system install or
# change the hashes used by the actual execution comparison.
set -eu
if [ "$#" != 2 ]; then echo 'usage: sh stage-musl.sh MUSL_1_2_6_TAR_GZ NEW_ROOT' >&2; exit 2; fi
archive=$1 out=$2
if [ -e "$out" ] || [ -L "$out" ]; then echo 'destination must be new' >&2; exit 2; fi
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT HUP INT TERM
cp -- "$archive" "$tmp/musl-1.2.6.tar.gz"
(cd "$tmp" && printf '%s\n' 'd585fd3b613c66151fc3249e8ed44f77020cb5e6c1e635a616d3f9f82460512a  musl-1.2.6.tar.gz' | sha256sum -c -)
mkdir -- "$tmp/src" "$tmp/build" "$tmp/root"
tar -xf "$tmp/musl-1.2.6.tar.gz" --strip-components=1 -C "$tmp/src"
prefix=$tmp/musl
(cd "$tmp/build" &&
  env -i PATH="$PATH" TMPDIR="$tmp" LC_ALL=C "$tmp/src/configure" --prefix="$prefix" --syslibdir="$prefix/lib" &&
  env -i PATH="$PATH" TMPDIR="$tmp" LC_ALL=C make -j "${JOBS:-2}" &&
  env -i PATH="$PATH" TMPDIR="$tmp" LC_ALL=C make install)
root=$tmp/root
mkdir -p -- "$root/usr/bin" "$root/usr/lib" "$root/lib"
ln -s ../usr/lib/libc.so "$root/lib/ld-musl-x86_64.so.1"
cp -- "$prefix/lib/libc.so" "$root/usr/lib/libc.so"
cc="$prefix/bin/musl-gcc"
env -i PATH="$PATH" TMPDIR="$tmp" LC_ALL=C "$cc" -march=x86-64 -fPIC -shared -s \
  -Wl,-soname,libricebox-pie-fixture.so.1 -Wl,-z,relro,-z,now \
  -o "$root/usr/lib/libricebox-pie-fixture.so.1" "$here/library.c"
env -i PATH="$PATH" TMPDIR="$tmp" LC_ALL=C "$cc" -march=x86-64 -fPIE -pie -s -Wl,-z,relro,-z,now \
  -Wl,--dynamic-linker=/lib/ld-musl-x86_64.so.1 -Wl,-rpath,'$ORIGIN/../lib' \
  -o "$root/usr/bin/ricebox-pie-fixture" "$here/main.c" -L"$root/usr/lib" -l:libricebox-pie-fixture.so.1
(cd "$root" && sha256sum -c "$here/musl-files.sha256")
mkdir -- "$out"
cp -R -- "$root/." "$out/"
