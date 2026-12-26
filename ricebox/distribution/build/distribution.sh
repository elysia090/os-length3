#!/bin/sh
# The root as layers (a web root: its index, packs and blobs, as a page reads it), made from a release root, with
# the machine it runs in (machine.ts, which says what making it needs and which made parts it takes instead).
#
#   sh ricebox/distribution/build/distribution.sh ROOT.tar.zst OUT [--name NAME] [--kernel FILE] ...
set -eu
[ "$#" -ge 2 ] || { echo "usage: sh ricebox/distribution/build/distribution.sh ROOT.tar.zst OUT" >&2; exit 2; }
build=$(cd "$(dirname "$0")" && pwd -P)
root=$1
out=$2
shift 2

# Compose privately. The publisher keeps recoverable old files in a sibling
# directory, outside the disposable workspace and published tree.
parent=${RICEBOX_STAGE_PARENT:-$(dirname "$out")}
mkdir -p "$parent"
work=$(mktemp -d "$parent/.ricebox-webroot.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
node "$build/distribution.ts" "$root" "$work/next" "$@"
node "$build/publish-tree.ts" "$work/next" "$out" "$parent"
printf 'Web root is in %s\n' "$out"
