#!/bin/sh
# muk in the machine: muk's own corpus (../../../muk/test/muk.sh, hostile.sh), run whole. The same muk that runs on
# Linux makes each box by the calls it makes there, and each box says of itself what it says there.
#
#   sh ricebox/distribution/verification/guest/muk.sh BUSYBOX [muk.sh|hostile.sh]...
#
# BUSYBOX: a static x86-64 busybox, the shell and the tools the corpus is written in. muk and what its tests run are
# made here; the corpus makes them itself by toolchain/build.sh, which in this root hands over what was made.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
ricebox=$(cd "$here/../../.." && pwd)
[ "$#" -ge 1 ] || { echo "usage: muk.sh BUSYBOX [muk.sh|hostile.sh]..." >&2; exit 2; }
busybox=$1; shift
[ "$#" -ge 1 ] || set -- muk.sh hostile.sh
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -p "$root/bin" "$root/tmp" "$root/prebuilt" "$root/repo/ricebox/toolchain" "$root/repo/ricebox/muk"
cp "$busybox" "$root/bin/busybox"
for applet in $("$busybox" --list); do [ "$applet" = busybox ] || ln -s busybox "$root/bin/$applet"; done
sh "$ricebox/toolchain/build.sh" "$ricebox/muk/src/muk.c" "$root/prebuilt/muk"
for unit in probe console; do sh "$ricebox/toolchain/build.sh" "$ricebox/muk/test/$unit.c" "$root/prebuilt/$unit"; done
cp -R "$ricebox/muk/test" "$ricebox/muk/src" "$root/repo/ricebox/muk/"
cat > "$root/repo/ricebox/toolchain/build.sh" <<'SH'
#!/bin/sh
# In place of the compiler: what was made of each source before this root was.
cp "/prebuilt/$(basename "$1" .c)" "$2"
SH
status=0
for script in "$@"; do
  if node "$ricebox/distribution/deployment/run.ts" --root "$root" /bin/sh "/repo/ricebox/muk/test/$script" /prebuilt/muk < /dev/null; then echo "ok   muk in the machine: $script"
  else echo "FAIL muk in the machine: $script"; status=1; fi
done
exit $status
