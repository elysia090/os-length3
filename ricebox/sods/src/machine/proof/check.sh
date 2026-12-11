#!/bin/sh
# No dependencies fetched, no prebuilt project proofs. Pinned proof checker.
set -eu
lean=${LEAN:-lean}
if [ "$("$lean" --short-version)" != 4.27.0 ] || [ "$("$lean" --githash)" != db93fe1608548721853390a10cd40580fe7d22ae ]; then
  echo 'Requires upstream Lean 4.27.0 (db93fe1608548721853390a10cd40580fe7d22ae)' >&2; exit 1
fi
out=$1
mkdir -p "$out"
export LEAN_PATH="$out"
cd "$(dirname "$0")"
"$lean" -DwarningAsError=true -o "$out/Cache.olean" Cache.lean
"$lean" -DwarningAsError=true -o "$out/Transitions.olean" Transitions.lean
"$lean" -DwarningAsError=true Audit.lean
"$lean" -DwarningAsError=true --run Witness.lean > "$out/expected.trace"
