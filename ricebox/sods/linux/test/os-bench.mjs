// Operating system costs on Sods: boot to PID 1's first request, then
// each operation of bench.c as the difference between two counts.
// node linux/test/os-bench.mjs COMPILER KERNEL MANIFEST [RUNS] [OPS]
import {readFile, readdir} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {startMachine} from '../../src/index.mjs';

const [compiler, kernel, manifest, runs = '5', only] = process.argv.slice(2);
const files = (await readdir(manifest)).sort();
const rootfs = await Promise.all(files.map(name => readFile(manifest + '/' + name)));
const [wasm, image] = await Promise.all([readFile(compiler), readFile(kernel)]);

// Counts per operation: the difference is the measured work.
const ops = {
  getppid: [1000, 21000], read64: [1000, 21000], write64: [1000, 21000],
  pipe: [1000, 11000], pingpong: [100, 1100], fork: [20, 220], exec: [10, 60],
  open: [500, 5500], stat: [500, 5500], fault: [100, 2100], mmap: [200, 4200],
};
const median = v => { const s = v.toSorted((a, b) => a - b); return (s[(s.length - 1) >> 1] + s[s.length >> 1]) / 2; };

const start = performance.now();
const cpu = await startMachine(wasm, {image, rootfs, ramBytes: 64 << 20, bootUnits: 400_000_000n});
const boot = performance.now() - start;
console.log(JSON.stringify({boot: {ms: +boot.toFixed(1), units: Number(cpu.work().units)}}));
try {
  const once = async (op, n) => {
    const before = cpu.work().units, t = performance.now();
    const r = await cpu.runBatch(['/usr/local/bin/sods-bench', op, String(n)], new Uint8Array(0), 20_000_000_000n);
    const ms = performance.now() - t;
    assert.deepEqual([r.exit, Buffer.from(r.stdout).toString().slice(0, 2), Buffer.from(r.stderr).toString()],
      [0, 'ok', ''], `${op} ${n}`);
    return {ms, units: Number(cpu.work().units - before)};
  };
  for (const [op, [low, high]] of Object.entries(ops)) {
    if (only && !only.split(',').includes(op)) continue;
    // Warm until a run compiles nothing new: the kernel paths an
    // operation reaches are compiled over several requests.
    for (let i = 0; i < 40; i++) {
      const before = cpu.resources().compilations;
      await once(op, high);
      if (cpu.resources().compilations === before) break;
    }
    const per = [], units = [];
    for (let i = 0; i < Number(runs); i++) {
      const [a, b] = i & 1 ? [await once(op, high), await once(op, low)].reverse() : [await once(op, low), await once(op, high)];
      per.push((b.ms - a.ms) / (high - low) * 1000);
      units.push((b.units - a.units) / (high - low));
    }
    console.log(JSON.stringify({op, us: +median(per).toFixed(3), min: +Math.min(...per).toFixed(3),
      units: Math.round(median(units))}));
  }
} finally {
  cpu.discard();
}
