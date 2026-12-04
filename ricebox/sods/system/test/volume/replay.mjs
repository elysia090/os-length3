import {spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
import {copyFile, mkdtemp, readFile, rm} from 'node:fs/promises';
import {createServer} from 'node:http';
import {resolve} from 'node:path';
import {setTimeout as sleep} from 'node:timers/promises';
import {fileURLToPath} from 'node:url';

const flags = process.argv.slice(2).filter(a => a.startsWith('--'));
const [fixture, chrome, ...extra] = process.argv.slice(2).filter(a => !a.startsWith('--'));
if (!fixture || extra.length || new Set(flags).size !== flags.length ||
    flags.some(a => !['--chrome-no-sandbox', '--chrome-only', '--node-only', '--fail-flush-only'].includes(a)) ||
    (flags.includes('--chrome-only') && (!chrome || flags.includes('--node-only'))) ||
    (flags.includes('--fail-flush-only') && (chrome || flags.length !== 1)))
  throw new Error('Usage: node replay.mjs FIXTURE [CHROME] [--chrome-no-sandbox|--chrome-only|--node-only|--fail-flush-only]');
const seed = await readFile(resolve(fixture, 'seed.ext4'));
const settings = {seed: createHash('sha256').update(seed).digest('hex')};
const runtime = /^\/runtime\/([a-z-]+(?:\/[a-z-]+){0,2}\.mjs)$/;
const assets = new Map([['/seed', seed]]);
for (const name of ['kernel', 'initramfs', 'vm', 'compiler']) {
  const data = await readFile(resolve(fixture, name + '.object'));
  for (const phase of ['write', 'read']) assets.set('/' + phase + '/' + name + '.object', data);
}
for (const phase of ['write', 'read']) {
  settings[phase] = (await readFile(resolve(fixture, phase, 'pin'), 'utf8')).trim();
  assets.set('/' + phase + '/release.json', await readFile(resolve(fixture, phase, 'release.json')));
}
const {promise: completion, resolve: completed} = Promise.withResolvers();
let seedReads = 0;
const server = createServer(async (request, response) => {
  try {
    const path = request.url;
    const script = path.match(runtime)?.[1];
    const send = (type, data) => response.writeHead(200, {
      'Content-Type': type, 'Content-Length': Buffer.byteLength(data),
    }).end(data);
    response.setHeader('Content-Security-Policy',
      "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'");
    if (request.method === 'POST' && path === '/receipt') {
      let body = '';
      for await (const next of request) {
        body += next;
        if (body.length > 4096) return response.writeHead(413).end();
      }
      const event = JSON.parse(body);
      if (typeof event.line === 'string') console.error(event.line);
      if (event.result) completed(event.result);
      return response.writeHead(204).end();
    }
    if (request.method !== 'GET') return response.writeHead(405).end();
    if (path === '/') return send('text/html',
      '<!doctype html><meta charset=utf-8><script type=module src=/runtime/test/volume/page.mjs></script>');
    if (path === '/settings') return send('application/json', JSON.stringify(settings));
    if (script) return send('text/javascript', await readFile(new URL('../../' + script, import.meta.url)));
    const data = assets.get(path);
    if (!data) return response.writeHead(404).end();
    if (path === '/seed') ++seedReads;
    const range = request.headers.range?.match(/^bytes=(\d+)-(\d+)$/);
    if (!request.headers.range) return send('application/octet-stream', data);
    if (!range || +range[2] < +range[1] || +range[2] >= data.length || +range[2] - +range[1] >= 65536)
      return response.writeHead(416).end();
    const cut = data.subarray(+range[1], +range[2] + 1);
    response.writeHead(206, {'Content-Length': cut.length,
      'Content-Range': 'bytes ' + range[1] + '-' + range[2] + '/' + data.length}).end(cut);
  } catch {
    response.writeHead(404).end();
  }
});

const work = await mkdtemp(resolve(fixture, '.volume-witness-'));
try {
  await new Promise((ready, fail) => {server.once('error', fail); server.listen(0, '127.0.0.1', ready);});
  const base = 'http://127.0.0.1:' + server.address().port + '/';
  if (!flags.includes('--chrome-only')) {
    const file = resolve(work, 'workspace.ext4');
    await copyFile(resolve(fixture, 'seed.ext4'), file);
    const fault = flags.includes('--fail-flush-only');
    for (const phase of fault ? ['write'] : ['write', 'read']) {
      const child = spawn(process.execPath, [fileURLToPath(new URL('./node.mjs', import.meta.url)),
        base, settings[phase], phase, file, ...(fault ? ['fail-flush'] : [])], {stdio: 'inherit'});
      await new Promise((done, fail) => {
        child.once('error', fail);
        child.once('exit', (code, signal) => code === 0 ? done() : fail(new Error(phase + ': ' + (signal ?? code))));
      });
    }
  }
  if (chrome && !flags.includes('--node-only')) {
    const child = spawn(chrome, [
      ...(flags.includes('--chrome-no-sandbox') ? ['--no-sandbox'] : []),
      // The serial/OPFS fixture does not use graphics. Do not create an
      // extra GPU subprocess that can abort the long isolated boot witness.
      '--headless', '--disable-gpu', '--in-process-gpu', '--disable-software-rasterizer',
      '--disable-dev-shm-usage', '--disable-background-networking',
      '--user-data-dir=' + resolve(work, 'chromium'), base,
    ], {stdio: ['ignore', 'ignore', 'pipe']});
    let logs = '';
    child.stderr.on('data', chunk => {logs = (logs + chunk.toString()).slice(-8192);});
    const exited = Promise.withResolvers();
    child.once('error', exited.reject);
    child.once('exit', (code, signal) => exited.resolve({error: 'Chromium exited: ' + (signal ?? code) + ' ' + logs}));
    try {
      const result = await Promise.race([completion, exited.promise,
        sleep(2450000, {error: 'Browser receipt timed out'}, {ref: false})]);
      if (result.error) throw new Error(result.error);
      if (seedReads !== 1 || result.results.length !== 2) throw new Error('OPFS was reseeded or not reopened');
      console.log(JSON.stringify({host: 'Chromium Worker OPFS', seedReads, ...result}));
    } finally {
      child.kill();
      await exited.promise.catch(() => {});
    }
  }
} finally {
  server.closeAllConnections();
  await new Promise(resolve => server.close(resolve));
  await rm(work, {force: true, recursive: true});
}
