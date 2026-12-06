import assert from 'node:assert/strict';
import {mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {createServer, type RequestListener} from 'node:http';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test, type TestContext} from 'node:test';
import {connectWebView2, parseEndpoint, type CdpTrace} from './webview2-cdp.ts';

const trace = (): CdpTrace => ({attempts: 0, stages: []});
async function listening(t: TestContext, respond: RequestListener) {
  const server = createServer(respond);
  await new Promise<void>((ok, no) => server.once('error', no).listen(0, '127.0.0.1', ok));
  t.after(() => server.close());
  const addr = server.address();
  assert.ok(addr && typeof addr === 'object');
  const profile = mkdtempSync(join(tmpdir(), 'why-webview2-cdp-'));
  const eb = join(profile, 'EBWebView');
  mkdirSync(eb);
  t.after(() => rmSync(profile, {recursive: true, force: true}));
  const url = (id: string) => 'ws://127.0.0.1:' + addr.port + '/devtools/browser/' + id;
  const announce = (id: string) => writeFileSync(join(eb, 'DevToolsActivePort'), addr.port + '\r\n/devtools/browser/' + id + '\r\n');
  return {profile, url, announce};
}

test('only an exact private browser endpoint is parsed', () => {
  assert.deepEqual(parseEndpoint('50000\r\n/devtools/browser/this_profile-1\r\n'),
    {port: 50000, url: 'ws://127.0.0.1:50000/devtools/browser/this_profile-1'});
  for (const invalid of ['', '50000', '65536\n/devtools/browser/valid', '1e3\n/devtools/browser/valid',
    '42\nws://192.0.2.1/devtools/browser/valid', '42\n/devtools/browser/valid\nextra']) assert.equal(parseEndpoint(invalid), null);
});

test('only matching /json/version admits sequential attempts, even when the first CDP handshake resets', async t => {
  let requests = 0;
  const server = await listening(t, (req, res) => {
    assert.equal(req.url, '/json/version');
    if (++requests === 1) { res.writeHead(503).end(); return; }
    res.end(JSON.stringify({webSocketDebuggerUrl: server.url(requests === 2 ? 'different' : 'expected')}));
  });
  server.announce('expected');
  const info = trace();
  const connected = await connectWebView2(server.profile, info, () => null, async url => {
    assert.equal(url, server.url('expected'));
    assert.ok(requests >= 3);
    if (info.attempts === 1) throw new Error('ECONNRESET');
    return 'connected';
  }, 5000);
  assert.equal(connected, 'connected');
  assert.equal(info.attempts, 2);
  assert.deepEqual(info.stages.map(s => s.state), ['/json/version: HTTP 503', '/json/version: private endpoint mismatch',
    '/json/version matched private endpoint', 'CDP: ECONNRESET', '/json/version matched private endpoint', 'CDP connected']);
});

test('a replaced port file is reread before the WebSocket is used', async t => {
  let requests = 0;
  const server = await listening(t, (_req, res) => {
    const old = ++requests === 1;
    if (old) server.announce('new');
    res.end(JSON.stringify({webSocketDebuggerUrl: server.url(old ? 'old' : 'new')}));
  });
  server.announce('old');
  const info = trace();
  const url = await connectWebView2(server.profile, info, () => null, async endpoint => endpoint, 5000);
  assert.equal(url, server.url('new'));
  assert.equal(info.attempts, 1);
  assert.ok(info.stages.some(s => s.state === 'private endpoint changed during discovery'));
});

test('a desktop that exits is not attached even if its /json/version just answered', async t => {
  let stopped = false;
  const server = await listening(t, (_req, res) => {
    stopped = true;
    res.end(JSON.stringify({webSocketDebuggerUrl: server.url('old')}));
  });
  server.announce('old');
  const info = trace();
  await assert.rejects(connectWebView2(server.profile, info, () => stopped ? 'desktop launcher exited: 1' : null,
    async () => assert.fail('must not attach after exit'), 5000), /desktop launcher exited: 1/);
  assert.equal(info.attempts, 0);
});
