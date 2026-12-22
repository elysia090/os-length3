// Two independent instances in the same JS realm. Alternate which goes
// first within every pair. Pass binaries supporting the same batch ABI.
import {startMachine} from '../../src/index.mjs';

export async function compare(before, after, image, rootfs, count = 12, reverse = false, minimal = false) {
  const machines = [], rows = [[], []];
  const order = flip => flip ? [1, 0] : [0, 1];
  const bytes = new TextEncoder(), text = new TextDecoder();
  const argv = minimal ? ['true'] : ['bash', '-c', 'cat | tr a-z A-Z; echo err >&2; exit 7'];
  try {
    for (const j of order(reverse)) {
      const t = performance.now();
      const vm = await startMachine(j ? after : before, {image, rootfs, bootUnits: 200_000_000n});
      machines[j] = vm;
      rows[j].push([performance.now() - t, vm.resources(), vm.work()]);
    }
    for (let i = 0; i < count; ++i) {
      const input = bytes.encode(minimal ? '' : 'hello ' + i);
      for (const j of order(Boolean(i % 2) !== reverse)) {
        const vm = machines[j], t = performance.now();
        const r = await vm.runBatch(argv, input, 100_000_000n);
        const elapsed = performance.now() - t;
        if (text.decode(r.stdout) !== (minimal ? '' : 'HELLO ' + i) ||
            text.decode(r.stderr) !== (minimal ? '' : 'err\n') ||
            r.exit !== (minimal ? 0 : 7) || (i === 0) !== (r.restoredPages === 0)) {
          throw new Error('unexpected output, status or checkpoint');
        }
        rows[j].push([elapsed, vm.resources(), vm.work(), r.restoredPages, text.decode(r.stdout)]);
      }
    }
    return rows;
  } finally {
    for (const vm of machines) vm?.discard();
  }
}
