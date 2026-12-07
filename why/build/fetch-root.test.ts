import assert from 'node:assert/strict';
import {execFile} from 'node:child_process';
import {createHash} from 'node:crypto';
import {copyFileSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {promisify} from 'node:util';
import {test, type TestContext} from 'node:test';
import {downloadRoot} from './fetch-root.ts';

function downloader(get: typeof fetch) {
  const delays: number[] = [];
  const download = (url: string, what: string) => downloadRoot(url, what, {
    get,
    async pause(ms) { delays.push(ms); },
    warn() {},
  });
  return {download, delays};
}

test('root download retries a body cut after HTTP 200, returning only the complete retry', async () => {
  let attempts = 0;
  const {download, delays} = downloader(async () => {
    if (++attempts > 1) return new Response('complete');
    return new Response(new ReadableStream({start(c) { c.enqueue(new Uint8Array([1])); c.error(new Error('body cut')); }}));
  });
  assert.equal((await download('https://test/root', 'root')).toString(), 'complete');
  assert.equal(attempts, 2);
  assert.deepEqual(delays, [4000]);
});

test('root download releases 5xx bodies before retry; 4xx is final', async () => {
  let calls = 0, cancelled = 0;
  const {download} = downloader(async () => new Response(new ReadableStream({cancel() { cancelled++; }}), {status: ++calls === 1 ? 503 : 404}));
  await assert.rejects(download('https://test/root', 'root'), /root: 404/);
  assert.equal(calls, 2);
  assert.equal(cancelled, 2);
});

test('root download caps both fetch and body failures at five attempts', async () => {
  for (const body of [false, true]) {
    let calls = 0;
    const {download, delays} = downloader(async () => {
      calls++;
      if (!body) throw new Error('fetch cut');
      return new Response(new ReadableStream({start(c) { c.error(new Error('body cut')); }}));
    });
    await assert.rejects(download('https://test/root', 'root'), /root: (fetch|body) cut/);
    assert.equal(calls, 5);
    assert.deepEqual(delays, [4000, 8000, 16000, 32000]);
  }
});

function pinnedFixture(t: TestContext) {
  const work = mkdtempSync(join(tmpdir(), 'why-root-download-'));
  t.after(() => rmSync(work, {recursive: true, force: true}));
  for (const file of ['why/build/fetch-root.ts', 'why/shipto/release-pins.ts', 'why/shipto/desktop-releases.json']) {
    const dest = join(work, file);
    mkdirSync(dirname(dest), {recursive: true});
    copyFileSync(new URL(`../../${file}`, import.meta.url), dest);
  }
  const file = 'fixture.tar.zst', body = 'one finished archive';
  const sha256 = createHash('sha256').update(body).digest('hex');
  const pins = join(work, 'why/prompt/roots/pins.rs');
  mkdirSync(dirname(pins), {recursive: true});
  writeFileSync(pins, `pub const RELEASES: &[Release] = &[Release { name: "fixture", version: "1", sha256: "${sha256}", bytes: ${Buffer.byteLength(body)}, file: "${file}", tag: "v1", web: "", }];`);
  return {work, file, body, cli: join(work, 'why/build/fetch-root.ts')};
}

test('concurrent downloaders leave one fully verified cache entry and no staging directories', {timeout: 15_000}, async t => {
  const {work, file, body, cli} = pinnedFixture(t);
  const arrivals = join(work, 'arrivals');
  mkdirSync(arrivals);
  const preload = join(work, 'download.ts');
  writeFileSync(preload, `
import {readdirSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
globalThis.fetch = async url => {
  if (url !== 'https://fixture.test/releases/v1/${file}') throw Error('unexpected URL');
  const arrivals = ${JSON.stringify(arrivals)};
  writeFileSync(join(arrivals, String(process.pid)), '');
  while (readdirSync(arrivals).length < 2) await new Promise(resolve => setTimeout(resolve, 10));
  return new Response(${JSON.stringify(body)});
};
`);
  const cache = join(work, 'package cache'), run = promisify(execFile);
  const args = ['--import', preload, cli, cache];
  const options = {cwd: work, env: {...process.env, WHY_RELEASES: 'https://fixture.test/releases'}, timeout: 10_000};
  const downloads = await Promise.all([run(process.execPath, args, options), run(process.execPath, args, options)]);
  const artifact = join(cache, file);
  for (const result of downloads) assert.equal(result.stdout.trim(), artifact);
  assert.equal(readFileSync(artifact, 'utf8'), body);
  assert.deepEqual(readdirSync(cache), [file]);
});

test('the fetch-root CLI verifies the completed retry before publishing anything', {timeout: 15_000}, async t => {
  const {work, file, body, cli} = pinnedFixture(t);
  const preload = join(work, 'cut.ts'), run = promisify(execFile);
  // Supply only the remote responses and the retry clock. Use the real CLI, release
  // pin parser, hashing, size check, cache directory, and file publication.
  writeFileSync(preload, `
import assert from 'node:assert/strict';
import {existsSync} from 'node:fs';
import {mock} from 'node:test';
mock.timers.enable({apis: ['setTimeout']});
let calls = 0;
globalThis.fetch = async url => {
  assert.equal(url, 'https://fixture.test/releases/v1/${file}');
  assert.equal(existsSync(process.argv[2]), false, 'nothing cached from a failed attempt');
  if (++calls === 2) return new Response(process.env.ROOT_RETRY_BYTES);
  assert.equal(calls, 1);
  return new Response(new ReadableStream({start(stream) {
    stream.enqueue(Uint8Array.of(42));
    setImmediate(() => {
      stream.error(new Error('cut after HTTP 200'));
      setImmediate(() => mock.timers.tick(4000));
    });
  }}));
};
`);
  await Promise.all([['valid', body], ['wrong-digest', 'x'.repeat(body.length)], ['truncated', body.slice(1)]].map(async ([kind, retry]) => {
    const cache = join(work, kind), artifact = join(cache, file);
    const execute = () => run(process.execPath, ['--import', preload, cli, cache], {
      cwd: work, env: {...process.env, WHY_RELEASES: 'https://fixture.test/releases', ROOT_RETRY_BYTES: retry}, timeout: 10_000,
    });
    if (kind === 'valid') {
      const {stdout, stderr} = await execute();
      assert.match(stderr, /cut after HTTP 200; again in 4 s/);
      assert.equal(stdout.trim(), artifact);
      assert.deepEqual(readdirSync(cache), [file]);
      assert.equal(readFileSync(artifact, 'utf8'), body);
    } else {
      await assert.rejects(execute(), (error: Error & {stderr?: string}) =>
        /cut after HTTP 200; again in 4 s/.test(error.stderr ?? '') && /this tree pins/.test(error.stderr ?? ''));
      assert.equal(existsSync(cache), false, 'no rejected bytes or staging files');
    }
  }));
});

test('native cache reuses exact bytes, repairs bad entries, and publishes no unpinned response', async t => {
  const work = mkdtempSync(join(tmpdir(), 'why-native-root-cache-'));
  t.after(() => rmSync(work, {recursive: true, force: true}));
  for (const file of ['why/build/fetch-root.ts', 'why/shipto/release-pins.ts', 'why/shipto/desktop-releases.json']) {
    const dest = join(work, file);
    mkdirSync(dirname(dest), {recursive: true});
    copyFileSync(new URL('../../' + file, import.meta.url), dest);
  }
  const file = 'pinned.tar.zst', valid = 'the exact native release test fixture';
  const bad = 'x'.repeat(valid.length), digest = createHash('sha256').update(valid).digest('hex');
  const pins = join(work, 'why/prompt/roots/pins.rs');
  mkdirSync(dirname(pins), {recursive: true});
  writeFileSync(pins, `pub const RELEASES: &[Release] = &[Release { name: "fixture", version: "1", sha256: "${digest}", bytes: ${valid.length}, file: "${file}", tag: "v1", web: "", }];`);
  const {fetchPinnedRoot, selectPinnedRoot} = await import(pathToFileURL(join(work, 'why/build/fetch-root.ts')).href) as typeof import('./fetch-root.ts');
  const previous = process.env.WHY_RELEASES;
  process.env.WHY_RELEASES = 'https://fixture.test/releases';
  t.after(() => {
    if (previous === undefined) delete process.env.WHY_RELEASES;
    else process.env.WHY_RELEASES = previous;
  });
  let reply = valid, requests = 0;
  t.mock.method(globalThis, 'fetch', async (url: Parameters<typeof fetch>[0]) => {
    assert.equal(url, 'https://fixture.test/releases/v1/' + file);
    requests++;
    return new Response(reply);
  });
  assert.equal(selectPinnedRoot().sha256, digest);
  assert.equal(selectPinnedRoot('1').file, file);
  assert.throws(() => selectPinnedRoot('unknown'), /pins no root/);

  const cache = join(work, 'native archive cache'), archive = join(cache, file);
  const expected = {path: archive, downloaded: true};
  assert.deepEqual(await fetchPinnedRoot(cache), expected);
  assert.equal(readFileSync(archive, 'utf8'), valid);
  assert.deepEqual(readdirSync(cache), [file]);
  assert.equal(requests, 1);
  assert.deepEqual(await fetchPinnedRoot(cache), {...expected, downloaded: false});
  assert.equal(requests, 1);

  writeFileSync(archive, bad);
  reply = bad;
  await assert.rejects(fetchPinnedRoot(cache), /this tree pins/);
  assert.equal(readFileSync(archive, 'utf8'), bad);
  assert.deepEqual(readdirSync(cache), [file]);
  assert.equal(requests, 2);
  const empty = join(work, 'still absent');
  await assert.rejects(fetchPinnedRoot(empty), /this tree pins/);
  assert.throws(() => readdirSync(empty), {code: 'ENOENT'});
  assert.equal(requests, 3);

  reply = valid;
  assert.deepEqual(await fetchPinnedRoot(cache), expected);
  assert.equal(readFileSync(archive, 'utf8'), valid);
  assert.equal(requests, 4);
  writeFileSync(archive, 'short');
  assert.deepEqual(await fetchPinnedRoot(cache), expected);
  assert.equal(readFileSync(archive, 'utf8'), valid);
  assert.deepEqual(readdirSync(cache), [file]);
  assert.equal(requests, 5);

  // A restored alias is not a candidate, even if its target has the right bytes.
  if (process.platform !== 'win32') {
    const aliased = join(work, 'alias-target');
    writeFileSync(aliased, valid);
    rmSync(archive);
    symlinkSync(aliased, archive);
    assert.deepEqual(await fetchPinnedRoot(cache), expected);
    assert.ok(lstatSync(archive).isFile());
    assert.equal(readFileSync(aliased, 'utf8'), valid);
    assert.equal(requests, 6);
  }
});
