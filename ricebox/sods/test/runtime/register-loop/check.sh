#!/bin/sh
set -eu
case "${1:-portable}" in
  portable|native-linux) export SODS_REGISTER_LOOP_ORACLE="${1:-portable}" ;;
  *) echo "usage: $0 [portable|native-linux]" >&2; exit 2 ;;
esac
cd "$(dirname "$0")/../.."
exec "${CARGO:-cargo}" test --frozen --offline --lib tier::register_loop:: -- --nocapture
