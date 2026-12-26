// cowboy with a real program: in a machine of its own (../../sods), a root's curl asks for a name, is given an address
// of cowboy's own, connects to it through Linux's own TCP and the machine's network card, and the link is dialled by
// the name it was meant for (here a socket of node's, to a server of this test's; in a page, a relay). Needs the web root
// this tree builds with (why/app/public/webroot) and cowboy as wasm (cargo build --release --target wasm32-unknown-unknown).
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {existsSync, readFileSync} from 'node:fs';
import {createServer, type RequestListener} from 'node:http';
import {connect} from 'node:net';
import {test, type TestContext} from 'node:test';
import {distributionTree, startGuest} from '../../distribution/deployment/guest.ts';
import {openDistribution} from '../../distribution/deployment/local.ts';
import {outside, type Dial} from '../host/outside.ts';
import {networkCard} from '../host/wire.ts';

const web = new URL('../../../why/app/public/webroot/', import.meta.url).pathname;
const wasm = new URL('../target/wasm32-unknown-unknown/release/cowboy.wasm', import.meta.url);
const skip = !(existsSync(`${web}webroot.json`) && existsSync(wasm)) && 'no web root or no cowboy.wasm';
// The card is given an address, everything is reached through it, and the resolver it is told of is cowboy's.
const NETWORK = 'ip link set eth0 up && ip addr add 198.51.100.2/24 dev eth0 && ip route add default dev eth0 && echo nameserver 198.18.0.1 > /etc/resolv.conf';

/** `line` run by the root's shell, every link dialled to `port` of this computer whatever its name: what it wrote, how it ended, and where it dialled. */
async function run(line: string, port: number) {
  const opened = openDistribution(web), dialled: string[] = [], decoder = new TextDecoder();
  let out = '', errors = '';
  const dial: Dial = (where, heard) => {
    dialled.push(where);
    const socket = connect({host: '127.0.0.1', port, allowHalfOpen: true});
    socket.on('connect', heard.opened);
    socket.on('data', bytes => heard.bytes(bytes as Buffer));
    socket.on('end', heard.ended);
    socket.on('error', () => heard.failed(111));
    return {send: bytes => { socket.write(bytes); }, finish: () => { socket.end(); }, close: () => { socket.destroy(); }};
  };
  try {
    const network = networkCard(await outside(readFileSync(wasm), dial));
    const guest = await startGuest(opened.machine(), distributionTree(opened),
      {output: bytes => { out += decoder.decode(bytes); }, errors: bytes => { errors += decoder.decode(bytes); }}, {network});
    try {
      const ended = guest.run({argv: ['/bin/sh', '-c', `${NETWORK} && ${line}`], env: ['PATH=/usr/bin:/bin:/usr/sbin:/sbin'], terminal: false});
      guest.end();
      const status = await ended >> 8;
      return {said: out, errors, status, dialled};
    } finally { await guest.close(); network.unplug(); }
  } finally { opened.close(); }
}
async function serve(t: TestContext, answer: RequestListener): Promise<number> {
  const server = createServer(answer);
  await new Promise<void>(go => server.listen(0, '127.0.0.1', go));
  t.after(() => { server.closeAllConnections(); server.close(); });
  return (server.address() as {port: number}).port;
}

test('a host is reached by its name: asked of cowboy, dialled by that name, its bytes both ways', {skip, timeout: 60_000}, async t => {
  const asked: string[] = [];
  const port = await serve(t, (request, answer) => { asked.push(`${request.method} ${request.url} ${request.headers.host}`); answer.end(`hello from ${request.headers.host}\n`); });
  const got = await run(`curl -sS http://Example.test:${port}/a?b=1`, port);
  assert.deepEqual([got.said, got.errors, got.status], [`hello from Example.test:${port}\n`, '', 0]);
  // By the name, as cowboy keeps it (lower case), not by the address the program was given for it.
  assert.deepEqual(got.dialled, [`example.test:${port}`]);
  assert.deepEqual(asked, [`GET /a?b=1 Example.test:${port}`]);
});

test('more than either side holds at a time arrives whole, each way', {skip, timeout: 60_000}, async t => {
  const big = Buffer.from(Uint32Array.from({length: 1 << 20}, (_, i) => Math.imul(i, 0x9e3779b1)).buffer);
  let sent = 0;
  const port = await serve(t, (request, answer) => { request.on('data', (bytes: Buffer) => { sent += bytes.length; }); request.on('end', () => answer.end(big)); });
  const got = await run(`head -c 3000000 /dev/zero | curl -sS --data-binary @- http://upload.test:${port}/ | sha256sum`, port);
  assert.equal(got.said.slice(0, 64), createHash('sha256').update(big).digest('hex'), got.errors);
  assert.equal(sent, 3_000_000);
});

test('no one listening is a refusal, and an address as it stands is dialled as it stands', {skip, timeout: 60_000}, async t => {
  const port = await serve(t, (_, answer) => answer.end('ok\n'));
  const got = await run(`curl -sS http://203.0.113.7:${port}/`, port);
  assert.equal(got.said, 'ok\n', got.errors);
  assert.deepEqual(got.dialled, [`203.0.113.7:${port}`]);
  const none = await run('curl -sS http://nobody.test:9/', 9);
  assert.equal(none.status, 7); // curl: could not connect
  assert.match(none.errors, /Could not connect|refused/i);
});
