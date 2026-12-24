// The time from a compiler and its inputs to the end of one request, for
// a machine that boots and for one resumed from a saved, warm copy.
// node linux/test/saved.mjs COMPILER KERNEL MANIFEST ARGV_JSON [RUNS]
// Every sample is a fresh process, and the two kinds alternate.
import {mkdtemp, readFile, readdir, rm, writeFile} from 'node:fs/promises';
import {execFileSync} from 'node:child_process';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {gzipSync} from 'node:zlib';
import {resumeMachine, startMachine} from '../../src/index.mjs';

const child = process.argv[2] === '--sample';
const [compilerPath, kernel, manifest, request, runs = '5', copy] = process.argv.slice(child ? 3 : 2);
const compiler = await readFile(compilerPath), argv = JSON.parse(request);
const once = cpu => cpu.runBatch(argv, new Uint8Array(0), 20_000_000_000n);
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
  const result = await once(cpu), end = performance.now();
  console.log(JSON.stringify({ready: ready - start, request: end - ready, compiled: cpu.resources().compilations,
    result: [result.exit, Buffer.from(result.stdout).toString('hex'), Buffer.from(result.stderr).toString('hex')]}));
  process.exit(0);
}

const work = await mkdtemp(join(tmpdir(), 'sods-saved-'));
try {
  const cpu = await (await boot())();
  // Warm until a request compiles nothing new.
  for (let i = 0, before = -1; i < 40 && before !== cpu.resources().compilations; i++) {
    before = cpu.resources().compilations;
    await once(cpu);
  }
  const {state, code} = cpu.save();
  cpu.discard();
  await writeFile(join(work, 'copy.state'), state);
  await writeFile(join(work, 'copy.wasm'), code);
  const samples = {boot: [], resume: []};
  for (let i = 0; i < Number(runs); i++) {
    for (const kind of i & 1 ? ['resume', 'boot'] : ['boot', 'resume']) {
      const args = [import.meta.filename, '--sample', compilerPath, kernel, manifest, request, runs];
      if (kind === 'resume') args.push(join(work, 'copy'));
      samples[kind].push(JSON.parse(execFileSync(process.execPath, args).toString()));
    }
  }
  const all = [...samples.boot, ...samples.resume];
  if (all.some(s => JSON.stringify(s.result) !== JSON.stringify(all[0].result))) throw new Error('the results differ');
  const median = values => values.sort((a, b) => a - b)[values.length >> 1];
  for (const [kind, rows] of Object.entries(samples)) console.log(JSON.stringify({kind,
    ready: +median(rows.map(r => r.ready)).toFixed(1), request: +median(rows.map(r => r.request)).toFixed(1),
    total: +median(rows.map(r => r.ready + r.request)).toFixed(1), compiled: median(rows.map(r => r.compiled))}));
  console.log(JSON.stringify({state: state.length, code: code.length, gzip: gzipSync(state).length + gzipSync(code).length}));
} finally { await rm(work, {recursive: true, force: true}); }
