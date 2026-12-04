// node replay.mjs EXTRACTED_RELEASE_DIRECTORY [CHROME] [--chrome-no-sandbox]
import {spawn} from 'node:child_process';
import {createReadStream} from 'node:fs';
import {stat} from 'node:fs/promises';
import {createServer} from 'node:http';
import {resolve} from 'node:path';
import {setTimeout as sleep} from 'node:timers/promises';
import {witness} from './witness.mjs';

const args = process.argv.slice(2), flags = args.filter(arg => arg.startsWith('--'));
const [release, chrome, ...extra] = args.filter(arg => !arg.startsWith('--'));
if (!release || extra.length || new Set(flags).size !== flags.length ||
    flags.some(flag => flag !== '--chrome-no-sandbox' && !/^--stock-relocation=[a-f0-9]{64}$/.test(flag)))
  throw new Error('Usage: node replay.mjs RELEASE_DIRECTORY [CHROME] [--chrome-no-sandbox] [--stock-relocation=PIN]');
const stock = flags.find(flag => flag.startsWith('--stock-relocation='));
const options = stock ? {stock: true, releasePin: stock.slice('--stock-relocation='.length)} : {};
const bootFiles = new Set(['release.json', 'kernel.object', 'initramfs.object', 'system.object', 'vm.object', 'compiler.object']);
const runtimeFiles = /^[a-z-]+(?:\/[a-z-]+)?\.mjs$/;
const served = [];
const server = createServer(async (request,response) => {
  const url = new URL(request.url, 'http://127.0.0.1'), path = url.pathname.slice(1);
  response.setHeader('Content-Security-Policy', "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'");
  if (request.method !== 'GET') {response.writeHead(405).end(); return;}
  if (path === 'probe-settings') {
    response.writeHead(200, {'Content-Type': 'application/json'});
    response.end(JSON.stringify(options));
    return;
  }
  if (!path) {
    response.writeHead(200, {'Content-Type': 'text/html'});
    response.end('<!doctype html><meta charset=utf-8><script type=module src=/runtime/test/web.mjs></script>');
    return;
  }
  try {
    if (path.startsWith('runtime/') && runtimeFiles.test(path.slice(8))) {
      response.setHeader('Content-Type', 'text/javascript');
      const stream = createReadStream(new URL('../' + path.slice(8), import.meta.url));
      stream.once('error', () => response.writeHead(404).end());
      response.once('close', () => stream.destroy());
      stream.pipe(response);
      return;
    }
    const [variant,name,...tail] = path.split('/');
    if (tail.length || !['good','missing','corrupt'].includes(variant) || !bootFiles.has(name)) {
      response.writeHead(404).end();
      return;
    }
    served.push(path);
    if (variant === 'missing' && name === 'kernel.object') {response.writeHead(404).end();return;}
    const file = resolve(release, name);
    const {size} = await stat(file);
    const range = request.headers.range;
    const match = range?.match(/^bytes=(\d+)-(\d+)$/);
    if (range && (!match || +match[1] > +match[2] || +match[2] >= size ||
        +match[2] - +match[1] >= 65536)) {response.writeHead(416).end();return;}
    const start = match ? +match[1] : 0, end = match ? +match[2] : size - 1;
    response.setHeader('Content-Length', end - start + 1);
    if (range) response.setHeader('Content-Range', 'bytes ' + start + '-' + end + '/' + size);
    response.writeHead(range ? 206 : 200, {'Content-Type': 'application/octet-stream'});
    const stream = createReadStream(file, {start,end});
    response.once('close', () => stream.destroy());
    stream.once('error', error => response.destroy(error));
    if (variant === 'corrupt' && name === 'kernel.object') {
      let first = true;
      for await (const data of stream) {
        if (first) {data[0] ^= 1; first = false;}
        response.write(data);
      }
      response.end();
    } else stream.pipe(response);
  } catch (error) {
    if (response.headersSent) response.destroy(error);
    else response.writeHead(404).end();
  }
});
await new Promise((ready,fail) => {server.once('error',fail);server.listen(0,'127.0.0.1',ready);});
const base = 'http://127.0.0.1:' + server.address().port + '/';

async function browser() {
  const child = spawn(chrome, [
    ...(flags.includes('--chrome-no-sandbox') ? ['--no-sandbox'] : []),
    '--headless','--disable-gpu','--disable-dev-shm-usage','--disable-background-networking',
    '--remote-debugging-port=0','about:blank',
  ], {stdio: ['ignore','ignore','pipe']});
  let ws, logs = '';
  try {
    const port = await Promise.race([
      new Promise((ok,fail) => {
        child.once('exit', () => fail(new Error(logs)));
        child.once('error', fail);
        child.stderr.on('data', b => {
          logs = (logs + b.toString()).slice(-8192);
          const match = /DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/.exec(logs);
          if (match) ok(match[1]);
        });
      }),
      sleep(10000, null, {ref: false}).then(() => {throw new Error('Chromium failed to launch: ' + logs);}),
    ]);
    const [tab] = await (await fetch('http://127.0.0.1:' + port + '/json/list')).json();
    ws = new WebSocket(tab.webSocketDebuggerUrl);
    await new Promise((ok,fail) => {ws.addEventListener('open',ok,{once:true});ws.addEventListener('error',fail,{once:true});});
    const pending = new Map();
    let id = 0;
    const call = (method, params = {}) => new Promise((ok,fail) => {
      pending.set(++id, {ok,fail});
      ws.send(JSON.stringify({id,method,params}));
    });
    ws.onmessage = ({data}) => {
      const reply = JSON.parse(data), request = pending.get(reply.id);
      if (request) {
        pending.delete(reply.id);
        if (reply.error) request.fail(new Error(reply.error.message));
        else request.ok(reply.result);
      }
    };
    ws.onclose = () => {for (const {fail} of pending.values()) fail(new Error('Chromium closed'));};
    await call('Page.navigate',{url: base});
    const end = performance.now() + 250000;
    while (performance.now() < end) {
      await sleep(250);
      const response = await call('Runtime.evaluate',{expression:'globalThis.witnessResult??null',returnByValue:true});
      const value = response.result?.value;
      if (value?.error) throw new Error(value.error);
      if (value?.result) return value.result;
    }
    throw new Error('Chromium Sods boot timed out');
  } finally {
    ws?.close();
    child.kill();
  }
}
const print = (host,result) => {
  const negative = served.filter(request => /^(missing|corrupt)\//.test(request));
  if (negative.length !== 4 || negative.some(request => /\/(vm|compiler)\.object$/.test(request)))
    throw new Error('Bad asset did not stop before loading the machine');
  console.log(JSON.stringify({host,...result},(_,value) => typeof value === 'bigint' ? String(value) : value));
  served.length = 0;
};
try {
  print('Node',await witness(base,options));
  if (chrome) print('Chromium Worker',await browser());
} finally {
  server.closeAllConnections();
  await new Promise((done,fail) => server.close(error => error ? fail(error) : done()));
}
