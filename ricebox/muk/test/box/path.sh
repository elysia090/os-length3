#!/bin/sh
# The actual execve search of a bundle, including when only a bare name (no directory) is tried.
# sh path.sh MUK PROBE   (the two freestanding binaries from toolchain/build.sh)
set -eu
[ "$#" = 2 ] || { echo 'usage: sh path.sh MUK PROBE' >&2; exit 2; }
muk=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
probe=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
mkdir -p "$t/rootfs/bin" "$t/rootfs/deny" "$t/rootfs/format"
cp "$probe" "$t/rootfs/bin/tool"
cp "$probe" "$t/rootfs/cwd-only"
: > "$t/rootfs/deny/tool"
printf 'not an executable\n' > "$t/rootfs/format/tool"
chmod 644 "$t/rootfs/deny/tool"
chmod 755 "$t/rootfs/format/tool"
uid=$(id -u); gid=$(id -g); ids=
# Root must explicitly lend the single identity the fixture maps; an unprivileged caller maps only itself.
[ "$uid" != 0 ] || { gid=0; ids='--ids 0-0'; }
n=0
check() { # NAME, optional PATH (last PATH where two are given), expected errno or 0 for success
  name=$1 path=$2 errno=$3
  env='"HOME=/unchanged"'
  [ "$#" = 3 ] || env="$env,\"PATH=$4\""
  [ "$path" = '(unset)' ] || env="$env,\"PATH=$path\""
  cat > "$t/config.json" <<JSON
{"ociVersion":"1.2.0","process":{"args":["$name","seven"],"env":[$env],"cwd":"/"},
 "root":{"path":"rootfs"},"linux":{"namespaces":[{"type":"pid"},{"type":"network"},{"type":"ipc"},{"type":"uts"},{"type":"mount"},{"type":"user"}],
 "uidMappings":[{"containerID":0,"hostID":$uid,"size":1}],"gidMappings":[{"containerID":0,"hostID":$gid,"size":1}]}}
JSON
  n=$((n + 1))
  st=0; "$muk" run $ids -b "$t" > "$t/out" 2> "$t/err" || st=$?
  if [ "$errno" = 0 ]; then
    [ "$st" = 7 ] && [ ! -s "$t/err" ] &&
      grep -Fxq "arg $name" "$t/out" && grep -Fxq 'arg seven' "$t/out" &&
      grep -Fxq 'env HOME=/unchanged' "$t/out" &&
      { [ "$path" = '(unset)' ] || grep -Fxq "env PATH=$path" "$t/out"; } && return
  else
    [ "$st" = 1 ] && [ ! -s "$t/out" ] && grep -Fxq "muk: exec $name (errno $errno)" "$t/err" && return
  fi
  echo "PATH case $n ($name, $path): status $st:" >&2; cat "$t/err" >&2; exit 1
}
# Absolute and relative executable paths bypass PATH; a missing PATH uses the built-in list.
check /bin/tool /missing 0
check bin/tool '' 0
check tool '(unset)' 0
# Both longer and shorter directory prefixes, a failed permission check, and the last of duplicate PATH entries.
check tool '/long-missing-entry:x:/cwd-only:/deny:bin' 0
check tool /bin 0 /missing
check tool /missing 2 /bin
# Interior/leading empty components mean cwd; an empty value or final colon adds no attempt.
check cwd-only ':/missing' 0
check cwd-only '/missing::/bin' 0
check cwd-only '' 2
check cwd-only '/missing:' 2
check '' ':' 2
check '' '/bin' 13
long=$(printf 'n%0127d' 0)
cp "$probe" "$t/rootfs/bin/$long"
check "$long" '/missing:/bin' 0
# ENOENT and ENOTDIR do not erase the last other errno. Two different such errors must not stop the search.
check tool '/deny:/format:/cwd-only:/missing' 8
check tool '/format:/deny:/missing' 13
check absent '/missing:/cwd-only' 2
printf 'ok   muk PATH search: %d bundle runs\n' "$n"
