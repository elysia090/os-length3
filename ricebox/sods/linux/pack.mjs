// Boot once, run the expected requests until their translation has settled,
// and write a machine that starts there. It goes to any number of hosts.
// node linux/pack.mjs COMPILER KERNEL ROOTFS_DIR REQUESTS_JSON OUT_DIR
//
// REQUESTS_JSON: {"ramMiB": 64, "rounds": 32, "prepare": ["cat"],
//   "requests": [{"argv": ["sh", "-c", "echo hi"], "stdin": ""}]}
// With `prepare` the machine waits inside that command, and each request
// is only its stdin. `rounds` counts how often each request runs.
import {createHash} from 'node:crypto';
import {mkdir, readFile, readdir, writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {gzipSync} from 'node:zlib';
import {resumeMachine, startMachine} from '../src/index.mjs';

const [compilerPath, kernel, layers, requestsPath, out] = process.argv.slice(2);
if (!out) throw new Error('usage: pack.mjs COMPILER KERNEL ROOTFS_DIR REQUESTS_JSON OUT_DIR');
const {ramMiB = 64, rounds = 32, prepare, requests} = JSON.parse(await readFile(requestsPath));
if (!requests?.length || !(rounds >= 1)) throw new Error('the requests are missing');
const compiler = await readFile(compilerPath), limit = 20_000_000_000n;
const rootfs = await Promise.all((await readdir(layers)).sort().map(name => readFile(join(layers, name))));
const run = (vm, {argv, stdin = ''}) => {
  const input = new TextEncoder().encode(stdin);
  return prepare ? vm.runInput(input, limit) : vm.runBatch(argv, input, limit);
};
const text = ({exit, stdout, stderr}) => JSON.stringify([exit, Buffer.from(stdout).toString('latin1'), Buffer.from(stderr).toString('latin1')]);

const vm = await startMachine(compiler, {image: await readFile(kernel), rootfs, copies: true, ramBytes: ramMiB << 20, bootUnits: 2_000_000_000n});
if (prepare) await vm.prepare(prepare, limit);
// Translation reviews what it has seen at requests 1, 2, 4, 8 and so on.
// End on a review, so that nothing seen before it is lost.
const total = 2 ** Math.ceil(Math.log2(rounds * requests.length));
const results = requests.map(() => new Set());
for (let i = 0; i < total; i++) results[i % requests.length].add(text(await run(vm, requests[i % requests.length])));
const {state, code} = vm.save();
vm.discard();

const copy = await resumeMachine(compiler, {state, code});
let compiled = 0;
for (const [i, request] of requests.entries()) {
  const result = text(await run(copy, request)), known = results[i];
  // A request that reports the time or a random number has many results.
  if (known.size === 1 && !known.has(result)) throw new Error(`the copy answers request ${i} with ${result}, not ${[...known][0]}`);
  compiled = copy.resources().compilations;
}
copy.discard();

await mkdir(out, {recursive: true});
const files = {};
for (const [name, bytes] of Object.entries({'compiler.wasm': compiler, 'machine.wasm': code, 'machine.state': state})) {
  const gzip = gzipSync(bytes);
  await writeFile(join(out, name), bytes);
  await writeFile(join(out, name + '.gz'), gzip);
  files[name] = {bytes: bytes.length, gzip: gzip.length, sha256: createHash('sha256').update(bytes).digest('hex')};
}
const manifest = {files, ramMiB, ...(prepare && {prepare}), requests, ran: total, compiledByCopy: compiled};
await writeFile(join(out, 'machine.json'), JSON.stringify(manifest, null, 2) + '\n');
console.log(JSON.stringify({ran: total, compiledByCopy: compiled, files}));
process.exit(0);
