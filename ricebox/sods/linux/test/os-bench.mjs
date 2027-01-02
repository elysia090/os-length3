// Operating system costs on Sods: boot to PID 1's first request, then
// each bench.c operation or shell loop as the difference between two counts.
// node linux/test/os-bench.mjs COMPILER KERNEL MANIFEST [RUNS] [OPS] [BEFORE]
// OPS is a comma-separated list or "all". With BEFORE, a second compiler
// boots its own machine in this process and every count runs on both,
// alternating which goes first, so host noise affects both alike.
// The first boot in a process also warms the host itself, so boot time
// is the median of fresh processes, alternating the two compilers.
import {readFile, readdir} from 'node:fs/promises';
import {execFileSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {startMachine} from '../../src/index.mjs';

const fresh = process.argv[2] === '--boot';
const [compiler, kernel, manifest, runs = '5', only = 'all', before] = process.argv.slice(fresh ? 3 : 2);
const files = (await readdir(manifest)).sort();
const rootfs = await Promise.all(files.map(name => readFile(manifest + '/' + name)));
const image = await readFile(kernel);

// Counts per operation: the difference is the measured work.
const ops = {
  getppid: [10000, 210000], read64: [10000, 210000], write64: [10000, 210000],
  pipe: [2000, 42000], pingpong: [100, 1100], fork: [20, 220], pages: [256, 4352], exec: [10, 60],
  open: [500, 5500], stat: [500, 5500], fault: [100, 2100], mmap: [200, 4200],
  mix: [100000, 2100000], calls: [100000, 2100000], shell: [1000, 10000],
};
const median = v => { const s = v.toSorted((a, b) => a - b); return (s[(s.length - 1) >> 1] + s[s.length >> 1]) / 2; };

async function machine(path) {
  const wasm = await readFile(path);
  const start = performance.now();
  const cpu = await startMachine(wasm, {image, rootfs, ramBytes: 64 << 20, bootUnits: 400_000_000n});
  const boot = {ms: +(performance.now() - start).toFixed(1), units: Number(cpu.work().units)};
  const once = async (op, n) => {
    const argv = op === 'shell'
      ? ['sh', '-c', `i=0; while [ $i -lt ${n} ]; do i=$((i+1)); done; echo "$i"; exit 37`]
      : ['/usr/local/bin/sods-bench', op, String(n)];
    const units = cpu.work().units, t = performance.now(), c = process.cpuUsage();
    const r = await cpu.runBatch(argv, new Uint8Array(0), 20_000_000_000n);
    const ms = performance.now() - t;
    const used = process.cpuUsage(c);
    const cpuMs = (used.user + used.system) / 1000;
    const stdout = Buffer.from(r.stdout).toString();
    assert.deepEqual([r.exit, op === 'shell' ? stdout : stdout.slice(0, 2), Buffer.from(r.stderr).toString()],
      op === 'shell' ? [37, n + '\n', ''] : [0, 'ok', ''], `${op} ${n}`);
    return {ms, cpuMs, units: Number(cpu.work().units - units)};
  };
  // Translations wait for requests 1, 2, 4, 8 and so on, so one request
  // that compiles nothing says little. The last review here is request 128.
  const warm = async (op, low, high) => {
    for (let i = 0; i < 130; i++) await once(op, low);
    for (let i = 0; i < 3; i++) await once(op, high);
  };
  return {cpu, boot, once, warm};
}

if (fresh) {
  const {cpu, boot} = await machine(compiler);
  cpu.discard();
  console.log(boot.ms);
  process.exit(0);
}
const compilers = before ? [compiler, before] : [compiler];
const boots = compilers.map(() => []);
for (let i = 0; i < 3; i++) {
  for (const j of i & 1 ? [...compilers.keys()].reverse() : [...compilers.keys()]) {
    boots[j].push(Number(execFileSync(process.execPath,
      [import.meta.filename, '--boot', compilers[j], kernel, manifest]).toString()));
  }
}
const machines = [await machine(compiler)];
if (before) machines.push(await machine(before));
machines.forEach((m, j) => { m.boot.ms = median(boots[j]); });
console.log(JSON.stringify(before ? {boot: machines[0].boot, before: machines[1].boot} : {boot: machines[0].boot}));
try {
  for (const [op, [low, high]] of Object.entries(ops)) {
    if (only !== 'all' && !only.split(',').includes(op)) continue;
    for (const m of machines) await m.warm(op, low, high);
    const per = machines.map(() => []), cpus = machines.map(() => []), units = machines.map(() => []);
    for (let i = 0; i < Number(runs); i++) {
      const order = i & 1 ? [...machines.keys()].reverse() : [...machines.keys()];
      for (const j of order) {
        const m = machines[j];
        let a, b;
        if (i & 1) { b = await m.once(op, high); a = await m.once(op, low); }
        else { a = await m.once(op, low); b = await m.once(op, high); }
        per[j].push((b.ms - a.ms) / (high - low) * 1000);
        cpus[j].push((b.cpuMs - a.cpuMs) / (high - low) * 1000);
        units[j].push((b.units - a.units) / (high - low));
      }
    }
    // Wall and process CPU time; CPU time excludes preemption by the host.
    const row = {op, us: +median(per[0]).toFixed(3), best: +Math.min(...per[0]).toFixed(3), cpu: +median(cpus[0]).toFixed(3), units: Math.round(median(units[0]))};
    if (before) Object.assign(row, {beforeUs: +median(per[1]).toFixed(3), beforeBest: +Math.min(...per[1]).toFixed(3), beforeCpu: +median(cpus[1]).toFixed(3)});
    console.log(JSON.stringify(row));
  }
} finally {
  for (const m of machines) m.cpu.discard();
}
