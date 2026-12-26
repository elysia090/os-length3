#!/bin/bash
# Reproducible test fixture from installed, trusted Debian 13 amd64 packages.
# Pass a new directory. The VM accepts other flat EROFS roots as well.
set -euo pipefail
umask 022
src=$(cd "$(dirname "$0")" && pwd)
out=$(realpath -m "$1")
test "$(dpkg --print-architecture)" = amd64
mkdir "$out"
cd "$out"
mkdir -p base/{usr/bin,usr/lib,usr/lib64,usr/local/bin,dev,sys,proc,tmp,run,var/tmp,home,workspace,etc}
for dir in bin lib lib64; do ln -s "usr/$dir" "base/$dir"; done
cp /usr/lib/os-release base/usr/lib/
ln -s ../usr/lib/os-release base/etc/os-release
printf 'root:x:0:0:root:/root:/bin/sh\nworker:x:1000:1000:worker:/home:/bin/sh\n' > base/etc/passwd
printf 'root:x:0:\nworker:x:1000:\n' > base/etc/group
ln -s dash base/usr/bin/sh
sh "$src/../../toolchain/build.sh" "$src/../../muk/src/init/command.c" base/init
chmod 755 base/init

# Keep package symlinks in /usr. Copy only the named programs and their libraries.
programs() {
    local dest=$1
    shift
    (cd / && cp -L --parents "$@" "$dest")
    ldd "$@" | awk '/=> \// {print $3} /^\t\// {print $1}' | sort -u |
        while read -r lib; do
            case "$lib" in /lib/*|/lib64/*) lib="/usr$lib" ;; esac
            (cd / && cp -L --parents "$lib" "$dest")
        done
}

pack() {
    mkfs.erofs -b4096 -T0 -x-1 -E noinline_data --all-root -U00000000-0000-0000-0000-000000000000 "$1.erofs" "$1"
}
programs "$out/base" /usr/bin/{bash,dash,cat,uname,tr,ls,id,sleep,timeout,true,env,grep,sed,mawk,wc,printf,head,dd,jq}
ln -s mawk base/usr/bin/awk
pack base

mkdir -p python/usr/{bin,lib}
programs "$out/python" /usr/bin/python3.13
ln -s python3.13 python/usr/bin/python3
cp -a /usr/lib/python3.13 python/usr/lib/
pack python

if [ "${GCC_LAYER:-0}" = 1 ]; then
    mkdir -p gcc/usr/{bin,lib,include}
    programs "$out/gcc" /usr/bin/{gcc,as,ld,make} "$(gcc -print-prog-name=cc1)" "$(gcc -print-prog-name=collect2)"
    (cd / && cp --parents "$(readlink -f "$(gcc -print-file-name=liblto_plugin.so)")" /usr/lib/x86_64-linux-gnu/libgcc_s.so.1 "$out/gcc")
    dpkg-query -L libc6-dev linux-libc-dev libgcc-14-dev gcc-14-x86-64-linux-gnu |
        while read -r name; do
            case "$name" in /usr/include/*|/usr/lib/*)
                if [ -f "$name" ] || [ -L "$name" ]; then echo "$name"; fi ;;
            esac
        done | (cd / && xargs -r cp -a --parents -t "$out/gcc")
    pack gcc
fi
