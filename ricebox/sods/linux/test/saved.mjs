// The time from a compiler and its inputs to the end of one request, for
// a machine that boots, for one resumed from a saved, warm copy, and for
// one resumed where the command first looks at its stdin. The request must
// read stdin, which is "sods\n", to be prepared.
// node linux/test/saved.mjs COMPILER KERNEL MANIFEST ARGV_JSON [RUNS]
// Every sample is a fresh process, and the kinds alternate.
import {mkdtemp, readFile, readdir, rm, writeFile} from 'node:fs/promises';
import {execFileSync} from 'node:child_process';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {gzipSync} from 'node:zlib';
import {resumeMachine, startMachine} from '../../src/index.mjs';

const child = process.argv[2] === '--sample';
const [compilerPath, kernel, manifest, request, runs = '5', copy, prepared] = process.argv.slice(child ? 3 : 2);
const compiler = await readFile(compilerPath), argv = JSON.parse(request);
const input = new TextEncoder().encode('sods\n'), limit = 20_000_000_000n;
const once = cpu => cpu.runBatch(argv, input, limit), finish = cpu => cpu.runInput(input, limit);
async function boot() {
  const image = await readFile(kernel);
  const rootfs = await Promise.all((await readdir(manifest)).sort().map(name => readFile(join(manifest, name))));
  return () => startMachine(compiler, {image, rootfs, ramBytes: 64 << 20, bootUnits: 400_000_000n});
}

if (child) {
  let open;
  if (copy) {
    const state = await readFile(copy + '.state'), code = await readFile(copy + '.wasm');
    open = () => resumeMachine(compiler, {state, code});
  } else open = await boot();
  const start = performance.now(), cpu = await open(), ready = performance.now();
  const result = await (prepared ? finish : once)(cpu), end = performance.now();
  console.log(JSON.stringify({ready: ready - start, request: end - ready, compiled: cpu.resources().compilations,
    result: [result.exit, Buffer.from(result.stdout).toString('hex'), Buffer.from(result.stderr).toString('hex')]}));
  process.exit(0);
}

const work = await mkdtemp(join(tmpdir(), 'sods-saved-'));
try {
  const cpu = await (await boot())();
  const samples = {boot: [], resume: []}, sizes = {};
  async function save(kind, request) {
    // Warm until a request compiles nothing new.
    for (let i = 0, before = -1; i < 40 && before !== cpu.resources().compilations; i++) {
      before = cpu.resources().compilations;
      await request(cpu);
    }
    const {state, code} = cpu.save();
    await writeFile(join(work, kind + '.state'), state);
    await writeFile(join(work, kind + '.wasm'), code);
    sizes[kind] = {state: state.length, code: code.length, gzip: gzipSync(state).length + gzipSync(code).length};
  }
  await save('resume', once);
  if (await cpu.prepare(argv, limit).then(() => true, () => false)) {
    samples.prepared = [];
    await save('prepared', finish);
  }
  cpu.discard();
  const kinds = Object.keys(samples);
  for (let i = 0; i < Number(runs); i++) {
    for (const kind of i & 1 ? kinds.toReversed() : kinds) {
      const args = [import.meta.filename, '--sample', compilerPath, kernel, manifest, request, runs];
      if (kind !== 'boot') args.push(join(work, kind));
      if (kind === 'prepared') args.push(kind);
      samples[kind].push(JSON.parse(execFileSync(process.execPath, args).toString()));
    }
  }
  const all = Object.values(samples).flat();
  if (all.some(s => JSON.stringify(s.result) !== JSON.stringify(all[0].result))) throw new Error('the results differ');
  const median = values => values.sort((a, b) => a - b)[values.length >> 1];
  for (const [kind, rows] of Object.entries(samples)) console.log(JSON.stringify({kind,
    ready: +median(rows.map(r => r.ready)).toFixed(1), request: +median(rows.map(r => r.request)).toFixed(1),
    total: +median(rows.map(r => r.ready + r.request)).toFixed(1), compiled: median(rows.map(r => r.compiled))}));
  console.log(JSON.stringify(sizes));
} finally { await rm(work, {recursive: true, force: true}); }
