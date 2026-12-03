// A real Chromium Worker owned by the real Prompt Session; no guest root, remote account or native window is needed.
import {test, expect} from '@playwright/test';
import {createServer, type ViteDevServer} from 'vite';
import {fileURLToPath} from 'node:url';

let server: ViteDevServer, origin: string;
test.beforeAll(async () => {
  server = await createServer({configFile: fileURLToPath(new URL('../../app/vite.config.ts', import.meta.url)),
    root: fileURLToPath(new URL('../../../', import.meta.url)), logLevel: 'silent',
    server: {host: '127.0.0.1', port: 0, hmr: false, watch: null},
    plugins: [{name: 'isolated-prompt-worker', configureServer(s) {
      s.middlewares.use((req, res, next) => {
        if (req.url === '/fixture.html') { res.setHeader('content-type', 'text/html'); res.end('<!doctype html><title>Prompt fixture</title>'); }
        else if (req.url === '/unavailable-kernel.js') { res.writeHead(404, {'content-type': 'text/javascript'}).end(); }
        else if (req.url === '/controlled-kernel.js') {
          res.setHeader('content-type', 'text/javascript');
          res.end('onmessage=({data})=>{if(data.type==="throw") throw Error("host exception"); if(data.type==="caught") postMessage({type:"error",message:"caught guest error"}); if(data.type==="retire") postMessage({type:"retiring"});}');
        } else next();
      });
    }}]});
  await server.listen();
  const address = server.httpServer?.address();
  if (!address || typeof address === 'string') throw Error('no fixture address');
  origin = 'http://127.0.0.1:' + address.port;
});
test.afterAll(async () => { await server?.close(); });

for (const mode of ['missing-script', 'throw', 'messageerror', 'caught'] as const) test('Prompt ends and releases a pending run: ' + mode, async ({page}) => {
  await page.goto(origin + '/fixture.html');
  const result = await page.evaluate(async mode => {
    const load = (p: string) => import(p);
    const {Session} = await load('/why/app/pages/bench/terminal.ts') as typeof import('../../app/pages/bench/terminal.ts');
    const {executionRoot} = await load('/why/prompt/userland.ts') as typeof import('../../prompt/userland.ts');
    const {useCore} = await load('/why/api/host.ts') as typeof import('../../api/host.ts');
    useCore(async name => ({ok: name === 'repo_tree' ? [] : name === 'prompt_bundle' ? {config: '{}', words: []} : null}));
    const root = {profile: 'canonical-aot-v1', generation: 'test', index: {}, executables: [], translator: null,
      muk: null, url: location.href} as unknown as Awaited<ReturnType<typeof executionRoot.load>>;
    let release!: () => void;
    const wait = mode === 'missing-script' ? new Promise<void>(ok => { release = ok; }) : Promise.resolve();
    executionRoot.load = () => wait.then(() => root);
    executionRoot.executablesNow = () => [];
    const workers: Worker[] = [];
    let terminated = 0;
    const Original = Worker;
    window.Worker = class extends Original {
      constructor(url: string | URL, options?: WorkerOptions) {
        if (!String(url).includes('/runtime/worker.ts')) { super(url, options); return; }
        super(mode === 'missing-script' ? '/unavailable-kernel.js' : '/controlled-kernel.js', {type: 'module'});
        workers.push(this);
      }
      override terminate() { if (workers.includes(this)) terminated++; super.terminate(); }
    };
    const until = async (f: () => boolean) => { for (let i=0;i<120 && !f();i++) await new Promise(r=>setTimeout(r,10)); };
    const s = new Session('test', {clipboard:false});
    document.body.append(s.element);
    let ends = 0, finished = false;
    s.watch(() => { if (s.ended) ends++; });
    const done = s.run('fixture').then(answer => { finished = true; return answer; });
    await until(() => !!workers.length && (mode === 'missing-script' || s.running));
    const worker = workers[0];
    const runningBeforeFault = s.running, oldMessage = worker?.onmessage;
    if (worker && mode === 'messageerror') worker.dispatchEvent(new MessageEvent('messageerror'));
    else if (worker && mode !== 'missing-script') worker.postMessage({type: mode});
    await until(() => finished && terminated > 0);
    const was = {ended: s.ended, running: s.running, finished, ends, terminated, runningBeforeFault,
      message: s.element.textContent, handlersCleared: !!worker && !worker.onerror && !worker.onmessageerror && !worker.onmessage};
    if (!s.ended) await s.stop(); // Unblock the predecessor too.
    release?.();
    await done;
    let staleSafe = true;
    if (mode === 'throw' && worker) {
      const next = new Session('test', {clipboard:false});
      const pending = next.run('successor');
      await until(() => next.running);
      worker.dispatchEvent(new ErrorEvent('error', {message:'late old failure', cancelable:true}));
      oldMessage?.call(worker, new MessageEvent('message', {data:{type:'error', message:'late old guest'}}));
      staleSafe = next.running && !next.ended && ends === 1;
      await next.stop(); await pending;
    }
    return {...was, staleSafe};
  }, mode);
  expect(result, JSON.stringify(result)).toMatchObject({ended: true, running: false, finished: true, ends: 1,
    terminated: 1, staleSafe: true, runningBeforeFault: mode !== 'missing-script', handlersCleared: true});
  if (mode === 'missing-script' || mode === 'messageerror') expect(result.message).toMatch(/Halted:/);
  if (mode === 'caught') expect(result.message).toContain('caught guest error');
  if (mode === 'throw') expect(result.message).toContain('host exception');
});
