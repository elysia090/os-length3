// Runs unchanged in a browser module and in Node. Fetching the inputs is
// outside the measurement. The request time includes rollback and result I/O.
import {startMachine} from '../../src/index.mjs';

const bytes = s => new TextEncoder().encode(s);
const text = b => new TextDecoder().decode(b);
function check(ok, message) {
  if (!ok) throw new Error(message);
}

export async function snapshot(compiler, image, rootfs, count = 6) {
  const report = [];
  let t = performance.now();
  const vm = await startMachine(compiler, {image, rootfs, bootUnits: 200_000_000n});
  report.push([performance.now() - t, vm.resources(), vm.work()]);
  const run = (argv, input, limit = 100_000_000n) => vm.runBatch(argv, input, limit);
  try {
    for (let i = 0; i < count; i++) {
      const input = bytes('hello ' + i);
      t = performance.now();
      const r = await run(['bash', '-c', 'cat | tr a-z A-Z; echo err >&2; exit 7'], input);
      const elapsed = performance.now() - t;
      check(text(r.stdout) === 'HELLO ' + i && text(r.stderr) === 'err\n' && r.exit === 7,
        'wrong shell output or status');
      check((i === 0) === (r.restoredPages === 0), 'unexpected rollback');
      report.push([elapsed, vm.resources(), vm.work(), r.restoredPages, text(r.stdout)]);
    }
    // Leave both an on-disk change and a nonempty input behind. A request
    // stopped in the middle must not contaminate a later one either.
    const a = await run(['sh', '-c', 'echo stale >/tmp/tag && head -c 32 /dev/urandom'], bytes('ignored'));
    check(a.exit === 0 && a.stdout.length === 32, 'first random read failed');
    for (const [argv, input, limit] of [
      [['bad\0arg']], [['cat'], new Uint8Array(4097)], [['true'], undefined, 1n],
    ]) {
      let refused = false;
      try { await run(argv, input, limit); } catch (err) { refused = err instanceof RangeError; }
      check(refused, 'invalid or over-budget request was accepted');
    }
    const b = await run(['sh', '-c', 'test ! -e /tmp/tag && cat && head -c 32 /dev/urandom']);
    check(b.exit === 0 && b.stdout.length === 32 && !b.stderr.length, 'snapshot leaked tmpfs or input');
    check(b.stdout.some((v, i) => a.stdout[i] !== v), 'random stream repeated');
    const block = Uint8Array.from({length: 4096}, (_, i) => i & 255);
    const echo = await run(['cat'], block);
    check(!echo.exit && echo.stdout.length === block.length &&
      echo.stdout.every((c, i) => c === block[i]), 'binary round trip failed');
    // A saved machine goes to other hosts. The last request is not in it.
    await run(['sh', '-c', 'cat; echo $0', 'final-argument'], bytes('final-input'));
    const {state} = vm.save(), found = word => {
      const w = bytes(word);
      for (let i = state.indexOf(w[0]); i >= 0; i = state.indexOf(w[0], i + 1)) if (w.every((c, k) => state[i + k] === c)) return true;
      return false;
    };
    check(!found('final-argument') && !found('final-input'), 'the saved machine holds the last request');
    return report;
  } finally {
    vm.discard();
  }
}
