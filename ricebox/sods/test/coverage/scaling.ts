// Runs every coverage loop in the Direct path at two sizes. A loop must
// exit and write exactly like native Linux; the time ratio between the
// sizes shows whether laps were solved or run one by one.
//   SODS_WASM=compiler.wasm node test/coverage/scaling.ts [filter]
import {readFile} from 'node:fs/promises';
import {performance} from 'node:perf_hooks';
import {assemble} from '../runtime/support.ts';
import {openDirect} from '../../src/sdk/index.ts';
import {probes} from './register-cases.ts';
import {cases} from './memory-cases.ts';
import {cases as cells} from './cell-cases.ts';

const run = await openDirect(await readFile(process.env.SODS_WASM!));
const filter = process.argv[2] ?? '';
type Loop = {label: string; sizes: [number, number]; code: (n: number) => string[]};
const loops: Loop[] = [
  ...[...probes, ...cells].map(p => ({label: p.area + ': ' + p.name, sizes: p.sizes ?? [1 << 20, 1 << 26], code: p.code})),
  ...cases.map(c => ({label: c.name, sizes: [c.sizes[1]!, c.sizes.at(-1)!] as [number, number], code: c.code})),
];
let failed = 0;
for (const loop of loops) {
  if (!loop.label.includes(filter)) continue;
  const times: number[] = [];
  let exact = true;
  for (const n of loop.sizes) {
    const {bytes, native} = await assemble(loop.code(n).join('\n'));
    let best = Infinity;
    for (let r = 0; r < 2; r++) {
      const chunks: Buffer[] = [];
      const t = performance.now();
      const status = await run(bytes, (_fd: number, d: Uint8Array) => (chunks.push(Buffer.from(d)), d.length),
        {randomBytes: new Uint8Array(16)});
      best = Math.min(best, performance.now() - t);
      exact &&= status === native.status && Buffer.concat(chunks).equals(native.stdout);
    }
    times.push(best);
  }
  const [a, b] = loop.sizes;
  // Solved laps cost the same at both sizes, up to a fixed compile time.
  const shape = b === a ? '' : times[1]! < 2 * times[0]! + 2 ? 'solved' : 'linear';
  if (!exact) failed++;
  console.log(`${loop.label.padEnd(30)} ${exact ? 'exact   ' : 'MISMATCH'} ` +
    `${times.map((t, i) => `2^${Math.log2(loop.sizes[i]!)} ${t.toFixed(1)}ms`).join('  ')}  ` +
    `${(times[1]! * 1e6 / b).toFixed(2)}ns/lap ${shape}`);
}
process.exitCode = failed ? 1 : 0;
