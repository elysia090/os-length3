# Otter performance evidence

Run the workload as you normally would. Otter says what it saw, what the
evidence can establish, and what comparison would make the result stronger.
It does not decide what should be implemented.

    cargo install --locked --path ricebox/otter/perf
    otter-perf run -- make -j4
    otter-perf run --json --warmup 1 --repeat 5 --label 'warm build' -- make -j4
    otter-perf trace chrome-trace.json

`run` is Linux-only. Trace import can be built on other Rust hosts. The
host CLI is independent of the guest command, catalog, Ricebox runtime
and Why. It reads no command line or environment out of another process;
it never attaches a tracer, adjusts a process's privileges, or uses a
network service. It runs only the command explicitly provided after `--`.

## Local command: elapsed time and CPU

- **Wall:** a monotonic interval from just before spawning the command
  until the direct child is reaped. The command gets its normal environment
  and stdin; its stdout and stderr go to stderr so stdout is one report.
  A workload that needs a distinct stdout sink can provide its own redirection.
  Ctrl-C under the normal foreground process group can stop both the
  command and Otter; it does not guarantee a final report.
- **Kernel-accounted CPU:** user and system CPU returned by Linux
  `wait4` (the child and descendants accounted through waits). This is
  neither wall time nor an attribution to a particular executable. Work
  done by an existing daemon, detached processes that remain after the
  direct child exits, and work outside that accounting may be missing.
- **Sampled process hot work:** Otter reads bounded same-UID PID, parent
  PID and start-tick snapshots from [procfs](https://www.kernel.org/doc/html/latest/filesystems/proc.html)
  to discover the launched subtree. It records names and CPU counters only
  for the root and revalidated descendants. Own user+system ticks exclude
  the child's descendants' CPU. Process names are observations, not
  stack samples or file identities; an exec between observations can be
  missed. Reaping, permission denials, fast children, and the scan cap can
  leave CPU unattributed. A bar charts presence between observations,
  not scheduled CPU or exact lifetime. Fork ancestry gives **no critical
  path**, even if children seem to finish in an obvious order.
- **Observer cost:** default sampling target is 20 ms, with backoff on slow
  scans. The report includes scans, their elapsed cost, tick resolution,
  read misses and caps; it never subtracts overhead from the result. For
  a control run the same workload with `--sample-ms 0` (wall and wait4
  only), or without Otter to measure the full wrapper. Counterbalance
  order, repeat, and check the outputs as well as elapsed time.
- **Warm or cold:** no cache is cleared. Warmup and repetition run the exact
  command again only when explicitly requested. `--label` is your label,
  not an inferred machine state. On a failed run all remaining
  iterations stop. Child exit code (or 128 + signal) is propagated.
  Launch errors return 127; malformed input, invalid dependency evidence,
  and internal measurement failures return 2.

## Traces: observed timestamps are not causality

Import a [Chrome Trace Event JSON capture](https://perfetto.dev/docs/getting-started/other-formats#chrome-json-format)
(raw array or the object with `traceEvents`). The importer reads complete
`X` events, synchronous `B/E` pairs and `M` track names; other phases and
incomplete spans are counted separately. Timestamps are microseconds,
regardless of `displayTimeUnit`, with exact conversion to signed
nanoseconds. Invalid or sub-nanosecond span values aren't rounded into
a causal edge. Files larger than 32 MiB or 250,000 records are rejected.

The timeline is the envelope of recorded timestamps, not necessarily the
whole workflow, and raw clocks across lanes may not be aligned. Hot
CPU is exclusive of complete recorded children **on the same thread
clock** when comparable CPU timestamps exist (`tts` plus `tdur` for
`X`, endpoint `tts` for `B/E`). Unrecorded work is not apportioned.
Crossing spans, missing child clocks and ambiguous CPU overlap leave
affected CPU unknown. A long elapsed event without that evidence is
not a CPU hotspot. Plain traces, including unbound flow markers,
do not produce a critical path.

### Adapter contract for a recorded dependency graph

An adapter can add a top-level `otter` declaration and stable
`args.otter_id` strings to complete spans. For example, the payload of
a workflow in which `reply` really waits for `compile` could be:

```json
{
  "traceEvents": [
    {"ph":"X","name":"request","pid":1,"tid":1,"ts":0,"dur":0,"args":{"otter_id":"start"}},
    {"ph":"X","name":"cc","pid":2,"tid":1,"ts":4,"dur":80,"args":{"otter_id":"compile"}},
    {"ph":"X","name":"reply","pid":1,"tid":1,"ts":106,"dur":0,"args":{"otter_id":"finish"}}
  ],
  "otter": {
    "schema":"otter.trace/v1",
    "clock":"capture-monotonic",
    "start":"start",
    "finish":"finish",
    "dependencies":[["start","compile"],["compile","finish"]]
  }
}
```

The adapter declares that named spans share a calibrated clock. An
explicit `args.otter_clock` differing from that clock invalidates any
edge using it. Both spans on each edge must be present and have unique
IDs, with predecessor end no later than successor start. A link between
overlapping spans must be described by additional true boundary spans,
not inferred from timestamps. Cycles, incompatible clocks or missing
edge endpoints are reported; a disconnected graph gives no endpoint
chain. `--require-critical` returns 2 if no validated chain can be
produced (ordinary unannotated imports are otherwise useful).

**Recorded critical work** is the longest sum of declared span durations
from start to finish. Parallel branches are not added together. A span
can include waiting; this is not CPU work, a scheduler model or a proof
that all dependencies were captured. Endpoint wall time and unattributed
time are reported separately. The optional counterfactual sets at most
one sampled path span's duration to zero and recomputes the longest
sum, including alternate chains. It predicts a change in the recorded
bound only, not the real wall-time change. Vary the candidate duration
alone and measure the same endpoint to test that connection.

## Reports and tests

`--json` emits `otter.perf/v1` with integer nanoseconds, distinct modes and
explicit unknown or inconsistent evidence. Timeline times are relative
to the capture start or first observed trace span. Display is bounded:
the full graph is used for analysis, with a timeline preview and top CPU
entries in the report. No external service or GUI is launched.

    cargo test --locked --manifest-path ricebox/otter/perf/Cargo.toml

Tests include overlapping branches with a join, alternate critical
chains, identical 100 ms timelines with different output gates,
missing dependencies, clocks that cannot be combined, cyclic graph
evidence, nested thread CPU, and command failure/output behavior.
