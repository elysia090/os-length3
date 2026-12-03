#!/usr/bin/env bash
# Snapshot only the flat cache the package builder owns, before/after it runs.
# Comparing file identities detects atomic publication by fetch_source without rereading the archives.
# fetch_source still checks the exact pin of every restored archive it uses.
set -euo pipefail
dir=$1
if [ -L "$dir" ] || { [ -e "$dir" ] && [ ! -d "$dir" ]; }; then
  echo 'root-source cache is not a real directory' >&2
  exit 1
fi
mkdir -p "$dir"
find -P "$dir" -mindepth 1 -maxdepth 1 -name '*.part' -type f -delete
if [ -n "$(find -P "$dir" -mindepth 1 -maxdepth 1 ! -type f -print -quit)" ]; then
  echo 'root-source cache contains a non-regular entry' >&2
  exit 1
fi
LC_ALL=C find -P "$dir" -mindepth 1 -maxdepth 1 -type f -printf '%D:%i:%s:%T@:%f\0' | LC_ALL=C sort -z
