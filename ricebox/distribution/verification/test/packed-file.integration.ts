// One program of a release run by itself (../../runtime/packed-file.ts), from a release as it is built: in Node, in a
// Worker of a browser, and with each thing it is given damaged. The machine's kernel is not used and is a stand-in.
//   CHROMIUM_PATH names a browser other than Playwright's own.
import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {after, before, test} from 'node:test';
import {fileURLToPath} from 'node:url';
import {build} from 'esbuild';
import {chromium} from '@playwright/test';
import {openDistribution, visitDistributionAssets} from '../../deployment/local.ts';
import {entriesOf, LINE} from '../../format/pack.ts';
import {preparePackedFile, type PackedFileRequest} from '../../runtime/packed-file.ts';
import {Description, FdTable, File} from '../../../tslinux/files.ts';
import {standIn} from '../../test/fixtures/distribution.ts';

const here = (path: string) => fileURLToPath(new URL(path, import.meta.url));
const program = '/usr/bin/proof', argument = randomBytes(8).toString('hex');
let work = '', out = '', native: {status: number | null; stdout: Buffer; stderr: Buffer};

before(() => {
  work = mkdtempSync(join(tmpdir(), 'packed-file-'));
  out = join(work, 'release');
  const elf = join(work, 'proof'), kernel = join(work, 'kernel');
  execFileSync(process.env.CC ?? 'cc', ['-O2', '-std=c17', '-nostdlib', '-static', '-no-pie', '-fno-pie', '-fno-stack-protector',
    '-fno-asynchronous-unwind-tables', '-Wl,--build-id=none,-e,_start', '-o', elf, here('fixtures/packed-program.c')]);
  native = spawnSync(elf, [argument], {timeout: 5000});
  assert.equal(native.status, 37);
  writeFileSync(kernel, 'not a kernel');
  const archive = standIn(work, '9.9.9', root => {
    writeFileSync(join(root, program), readFileSync(elf));
    chmodSync(join(root, program), 0o755);
    writeFileSync(join(root, 'usr/bin/data'), readFileSync(elf), {mode: 0o644});
  });
  execFileSync(process.execPath, [here('../../build/distribution.ts'), archive, out, '--kernel', kernel], {stdio: 'pipe'});
});
after(() => rmSync(work, {recursive: true, force: true}));

function request(t: {after(run: () => void): void}, change: Partial<PackedFileRequest> = {}) {
  const web = openDistribution(out), ranges: [number, number][] = [], blobs: string[] = [];
  t.after(web.close);
  const file = web.index.files.find(file => file.path === program)!;
  const names = Object.fromEntries(Object.entries(web.index.machine!).map(([name, blob]) => [blob.path, name]));
  return {web, file, ranges, blobs, table: entriesOf(web.index)[file.pack]!.size * LINE, request: {
    about: web.about, index: readFileSync(join(out, web.about.index.path)), program,
    async read(asset) { blobs.push(names[asset.path]!); return readFileSync(join(out, asset.path)); },
    async range(pack, at, length) { ranges.push([at, length]); return web.readRange(pack, at, length, new Uint8Array(length)); },
    ...change,
  } satisfies PackedFileRequest};
}

test('it runs as natively, any number of times, from its own bytes and two parts of the machine', async t => {
  const {request: asked, file, table, ranges, blobs} = request(t), run = await preparePackedFile(asked);
  for (let i = 0; i < 2; i++) {
    const fds = new FdTable(), stdout = new File(), stderr = new File();
    fds.install(new Description('file', {node: stdout, flags: 1}), {fd: 1});
    fds.install(new Description('file', {node: stderr, flags: 1}), {fd: 2});
    try { assert.equal(await run(fds, {argv: [program, argument]}), native.status); } finally { fds.letGo(); }
    assert.deepEqual(Buffer.from(stdout.bytes()), native.stdout);
    assert.deepEqual(Buffer.from(stderr.bytes()), native.stderr);
  }
  assert.ok(!file.raw, 'the release compressed it');
  assert.deepEqual(ranges, [[0, table], [file.at, file.len]]);
  assert.deepEqual(blobs, ['compiler', 'decoder']);
});

test('what is not the release is refused before a byte of the program is asked for', async t => {
  const first = request(t).request, wrong = Uint8Array.from(first.index);
  wrong[0]! ^= 1;
  for (const [change, reason] of [
    [{index: wrong}, /not the index/],
    [{program: '/usr/bin/none'}, /not one file/],
    [{program: '/usr/bin/data'}, (error: NodeJS.ErrnoException) => Number.isInteger(error.errno)],
    [{maxBytes: 64}, /outside the size/],
    [{read: async (asset: {path: string}) => { const bytes = readFileSync(join(out, asset.path)); bytes[bytes.length - 1]! ^= 1; return bytes; }}, /not the compiler/],
  ] as const) {
    const {request: asked, ranges} = request(t, change);
    await assert.rejects(preparePackedFile(asked), reason);
    assert.deepEqual(ranges, []);
  }
});

test('the table and the program are each checked, and so is their length', async t => {
  const {web, file} = request(t);
  for (const [damage, reason] of [
    [(at: number, bytes: Uint8Array) => at === 0 ? bytes.subarray(1) : bytes, /wrong length/],
    [(at: number, bytes: Uint8Array) => { if (at === 0) bytes[0]! ^= 1; return bytes; }, /table/],
    [(at: number, bytes: Uint8Array) => { if (at === file.at) bytes[0]! ^= 1; return bytes; }, /not the file/],
  ] as const) {
    const {request: asked} = request(t, {range: async (pack, at, length) => damage(at, web.readRange(pack, at, length, new Uint8Array(length)))});
    await assert.rejects(preparePackedFile(asked), reason);
  }
  await assert.rejects(preparePackedFile(request(t, {sourceSha256: '0'.repeat(64)}).request), /not the program asked for/);
});

test('a Worker of a browser runs it from the static files alone', {timeout: 60_000}, async () => {
  const site = new Map<string, Uint8Array>();
  visitDistributionAssets(out, {base: 'release'}, (name, bytes) => { site.set('/' + name, bytes); });
  const [worker] = (await build({entryPoints: [here('fixtures/packed-file.worker.ts')], bundle: true, format: 'esm',
    platform: 'browser', target: 'es2022', external: ['node:*'], write: false})).outputFiles;
  site.set('/', Buffer.from('<!doctype html><title>One program</title>'));
  site.set('/worker.js', worker!.contents);
  const server = createServer(({url = '', headers}, answer) => {
    const bytes = site.get(url), range = /^bytes=(\d+)-(\d+)$/.exec(headers.range ?? '');
    if (!bytes) return void answer.writeHead(404).end();
    answer.setHeader('Content-Type', url === '/' ? 'text/html' : url.endsWith('.js') ? 'text/javascript' : 'application/octet-stream');
    answer.setHeader('Content-Security-Policy', "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'");
    if (range) answer.writeHead(206).end(bytes.subarray(Number(range[1]), Number(range[2]) + 1));
    else answer.end(bytes);
  });
  const browser = await chromium.launch({executablePath: process.env.CHROMIUM_PATH});
  await new Promise<void>(done => server.listen(0, '127.0.0.1', done));
  try {
    const page = await browser.newPage(), address = server.address();
    assert.ok(address && typeof address === 'object');
    await page.goto(`http://127.0.0.1:${address.port}/`);
    const said = await page.evaluate(input => new Promise(done => {
      const worker = new Worker('/worker.js', {type: 'module'});
      worker.onmessage = ({data}) => done(data);
      worker.onerror = ({message}) => done({failure: message});
      worker.postMessage(input);
    }), {program, argument});
    const twice = (bytes: Buffer) => [...bytes, ...bytes];
    assert.deepEqual(said, {status: [37, 37], out: [twice(native.stdout), twice(native.stderr)]});
  } finally { await browser.close(); server.close(); }
});
