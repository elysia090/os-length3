import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {existsSync, mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {after, before, test} from 'node:test';
import {gunzipSync} from 'node:zlib';
import {makeWebroot, standIn} from '../../ricebox/distribution/test/fixtures/distribution.ts';
import {PARTS, readMachine} from '../../ricebox/distribution/format/machine.ts';
import type {About, Index} from './userland.ts';

// What a Prompt in a browser is given of why: the root's own files at their
// own paths, nothing in place of them. Served from why made from a stand-in
// root (ricebox/distribution/test/fixtures/distribution.ts), as the page fetches it.

const sha = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');
let work = '', out = '';
const asked: string[] = [];

before(() => {
  work = mkdtempSync(join(tmpdir(), 'webroot-page-'));
  out = join(work, 'webroot');
  const r = makeWebroot(standIn(work, '9.9.9'), out, work, ['--name', 'why']);
  assert.equal(r.status, 0, r.stderr);
  // The page's origin: /webroot/… is the directory webroot.ts wrote.
  Object.assign(globalThis, {location: new URL('http://page.test/')});
  globalThis.fetch = (async (input: string | URL | Request) => {
    const path = new URL(String(input), 'http://page.test/').pathname;
    asked.push(path);
    const file = join(out, path.replace(/^\/webroot\//, ''));
    if (!path.startsWith('/webroot/') || !existsSync(file)) return new Response('', {status: 404});
    return new Response(readFileSync(file), {headers: {'content-type': path.endsWith('.json') ? 'application/json' : 'application/octet-stream'}});
  }) as typeof fetch;
});
after(() => rmSync(work, {recursive: true, force: true}));

test("a Prompt is given the whole root by its index, and the machine that runs it", async () => {
  // Checked in a Worker of its own in a page, which Node has none of: here the page's thread checks.
  const {root} = await import('./userland.ts');
  const webroot = await root.load();
  const about = JSON.parse(readFileSync(join(out, 'webroot.json'), 'utf8')) as About;
  const index = JSON.parse(readFileSync(join(out, about.index.path), 'utf8')) as Index;
  assert.deepEqual([webroot.about.version, webroot.about.sha256], ['9.9.9', about.sha256]);
  assert.deepEqual(webroot.root, {index, url: 'http://page.test/webroot/'});
  const machine = readMachine(index.machine);
  assert.ok(webroot.machine.compiler instanceof WebAssembly.Module);
  const {start, compiler: _, ...rest} = webroot.machine;
  assert.ok('kernel' in start);
  for (const [name, bytes] of Object.entries({...rest, ...start}) as [keyof typeof machine, Uint8Array][]) {
    assert.deepEqual(new Uint8Array(gunzipSync(readFileSync(join(out, machine[name].path)))), bytes);
  }
  // What a first Prompt waits for: no pack, as the Worker reads those when programs open them.
  assert.deepEqual([...new Set(asked)].sort(),
    [...new Set(['webroot.json', 'warm.json', about.index.path, ...PARTS.map(name => machine[name].path)])].map(path => `/webroot/${path}`).sort());
});

test('webroot.json names what why is: the version and the root digest why/prompt/roots/pins.rs pins, and the index by its digest', () => {
  const about = JSON.parse(readFileSync(join(out, 'webroot.json'), 'utf8')) as About;
  const bytes = readFileSync(join(out, about.index.path));
  assert.equal(sha(bytes), about.index.sha256);
  assert.equal(bytes.length, about.index.size);
  const index = JSON.parse(bytes.toString('utf8')) as Index;
  assert.deepEqual([index.version, index.sha256, index.codec], [about.version, about.sha256, 'zstd']);
  // The links and directories of the root are the index's, the /bin of merged /usr among them.
  assert.ok(index.links.some((l) => l.path === '/bin' && l.target === 'usr/bin'));
});

// why this build carries, when it carries one (npm run webroot, or prompt-files.ts): what webroot.json names is beside it.
const built = new URL('../../why/app/public/webroot/', import.meta.url);
test('the why in public/ is whole: its index is the digest webroot.json says, and names only what is there', {skip: !existsSync(new URL('webroot.json', built))}, () => {
  const about = JSON.parse(readFileSync(new URL('webroot.json', built), 'utf8')) as About;
  const bytes = readFileSync(new URL(about.index.path, built));
  assert.equal(sha(bytes), about.index.sha256);
  const index = JSON.parse(bytes.toString('utf8')) as Index;
  for (const p of index.packs) assert.ok(existsSync(new URL(`packs/${p.name}`, built)), p.name);
  // Released with its machine, or before that: then one is made beside it.
  const beside = new URL('machine.json', built);
  const said = index.machine ?? (existsSync(beside) ? JSON.parse(readFileSync(beside, 'utf8')) : null);
  if (said) for (const blob of Object.values(readMachine(said))) assert.equal(sha(readFileSync(new URL(blob.path, built))), blob.sha256);
});
