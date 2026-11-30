#!/usr/bin/env bash
# Replay an independently supplied, exact, compact fixture on loopback.
set -euo pipefail
cd -- "$(dirname -- "$0")"
baseline="$(realpath "${BASELINE:?path to the compact fixture}")"
: "${CHROME:?path to Chrome}" "${PLAYWRIGHT:?path to Playwright}"
mkdir -p candidate/assets runs
python3 preflight.py "$baseline"
cp "$baseline"/{page.js,index.html,worker.js,pins.js,bulk-unshared.wasm} candidate/
cargo build --release --locked --manifest-path reindex/Cargo.toml
python3 fuse.py "$baseline"
diff -u evidence/substitution.json substitution.new.json
python3 check.py "$baseline" > verification.new.json
diff -u evidence/verification.json verification.new.json
echo 'd9b1c2a9971589000d430c6fdd36e604677196a807b59002732f4a2ef78fb57c  candidate/assets/peer.fragments.json' | sha256sum --check -

exec 9>"${PERF_LOCK:-./perf.lock}"
flock -x 9
root=$PWD
new_port=${NEW_PORT:-8684}
control_port=${CONTROL_PORT:-8685}
test "$new_port" != "$control_port"
(cd "$root/candidate"; exec python3 "$root/serve.py" "$new_port") >serve-new.log 2>&1 & candidate_pid=$!
(cd "$baseline"; exec python3 "$root/serve.py" "$control_port") >serve-control.log 2>&1 & control_pid=$!
trap 'kill "$candidate_pid" "$control_pid" 2>/dev/null || true' EXIT

for port in "$new_port" "$control_port"; do
  for i in {1..40}; do
    kill -0 "$candidate_pid" "$control_pid"
    if curl -sf -o /dev/null "http://127.0.0.1:$port/"; then break; fi
    sleep .1
  done
  curl -sf -o /dev/null "http://127.0.0.1:$port/"
done
for sample in N0 C1 N1 N2 C2 C3 N3 C4 N4 N5 C5 C6 N6 N7 C7; do
  case "$sample" in C*) port=$control_port;; N*) port=$new_port;; esac
  args=()
  case "$sample" in [CN][4-7]) args=(--cold);; esac
  URL="http://127.0.0.1:$port/" node measure.cjs "${args[@]}" >"runs/$sample.json"
done
python3 summarize.py --runs runs > summary.new.json
