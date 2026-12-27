import {readFileSync} from 'node:fs';
import {get} from 'node:http';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';

type Endpoint = {port: number; url: string};
export type CdpTrace = {port?: number; attempts: number; stages: {ms: number; state: string}[]};

export function parseEndpoint(body: string): Endpoint | null {
  const [port, path, ...extra] = body.trim().split(/\r?\n/);
  if (extra.length || !/^\d{1,5}$/.test(port ?? '') || !/^\/devtools\/browser\/[\w-]+$/.test(path ?? '')) return null;
  const n = Number(port);
  return n > 0 && n <= 65535 ? {port: n, url: 'ws://127.0.0.1:' + n + path} : null;
}

// Read only the test browser's announced endpoint. Do not hunt ports or attach to any other profile.
function endpoint(profile: string): {value: Endpoint | null; state: string} {
  let state = 'waiting for a private DevToolsActivePort file';
  for (const sub of ['EBWebView', '']) {
    try {
      const value = parseEndpoint(readFileSync(join(profile, sub, 'DevToolsActivePort'), 'utf8'));
      if (value) return {value, state: 'private endpoint announced'};
      state = 'private DevToolsActivePort incomplete or invalid';
    } catch (err) {
      const code = (err as NodeJS.ErrnoException).code;
      if (code === 'ENOENT') continue;
      if (!['EBUSY', 'EACCES', 'EPERM'].includes(code ?? '')) throw err;
      state = 'reading private DevToolsActivePort: ' + code;
    }
  }
  return {value: null, state};
}

function readVersion(where: Endpoint, timeout: number): Promise<string | null> {
  return new Promise(resolve => {
    const failed = (err: NodeJS.ErrnoException) => resolve('/json/version: ' + (err.code ?? err.name));
    // Connect directly to IPv4 loopback, without a proxy, redirects, or any external URL.
    const req = get({hostname: '127.0.0.1', port: where.port, path: '/json/version', agent: false,
      signal: AbortSignal.timeout(timeout)}, res => {
      res.on('error', failed);
      if (res.statusCode !== 200) { resolve('/json/version: HTTP ' + res.statusCode); res.destroy(); return; }
      let body = '';
      res.setEncoding('utf8').on('data', text => {
        body += text;
        if (body.length > 16384) { resolve('/json/version: too large'); res.destroy(); }
      });
      res.on('end', () => {
        try {
          resolve(JSON.parse(body)?.webSocketDebuggerUrl === where.url ? null : '/json/version: private endpoint mismatch');
        } catch { resolve('/json/version: invalid JSON'); }
      });
    });
    req.on('error', failed);
  });
}

export async function connectWebView2<T>(profile: string, trace: CdpTrace, stopped: () => string | null,
  connect: (url: string, timeout: number) => Promise<T>, budget = 60_000): Promise<T> {
  const start = performance.now(), remaining = () => Math.floor(budget - (performance.now() - start));
  const note = (state: string) => {
    if (trace.stages.at(-1)?.state !== state) trace.stages.push({ms: Math.round(performance.now() - start), state});
  };
  while (remaining() > 0 && trace.attempts < 4) {
    const exit = stopped();
    if (exit) { note(exit); throw new Error(exit); }
    const {value, state} = endpoint(profile);
    if (!value) note(state);
    else {
      trace.port = value.port;
      const unavailable = await readVersion(value, Math.max(1, Math.min(1500, remaining())));
      if (unavailable) note(unavailable);
      else {
        const exited = stopped();
        if (exited) { note(exited); throw new Error(exited); }
        // A restarted renderer can replace the port file during discovery; never attach to the old socket.
        if (endpoint(profile).value?.url !== value.url) { note('private endpoint changed during discovery'); continue; }
        note('/json/version matched private endpoint');
        trace.attempts++;
        try {
          const browser = await connect(value.url, Math.max(1, Math.min(6000, remaining())));
          note('CDP connected');
          return browser;
        } catch (err) {
          const detail = err instanceof Error ? err.message.split('\n')[0]! : String(err);
          note('CDP: ' + detail.replaceAll(value.url, '(private endpoint)'));
        }
      }
    }
    if (remaining() > 0) await delay(Math.min(200, remaining()));
  }
  const exit = stopped();
  if (exit) note(exit);
  throw new Error(exit ?? trace.stages.at(-1)?.state ?? 'WebView2 did not announce a private endpoint');
}
