// Run the guest Mirror and the Prompt's writeback adapter against the product's Rust/Wasm Worker and IndexedDB.
import {expect, test} from '@playwright/test';
import {createServer, type ViteDevServer} from 'vite';
import {fileURLToPath} from 'node:url';

let server: ViteDevServer, origin: string;
test.beforeAll(async () => {
  server = await createServer({configFile: fileURLToPath(new URL('../../app/vite.config.ts', import.meta.url)),
    root: fileURLToPath(new URL('../../../', import.meta.url)), logLevel: 'silent',
    server: {host: '127.0.0.1', port: 0, hmr: false, watch: null},
    plugins: [{name: 'prompt-writeback-disk-fault', enforce: 'pre',
      // Only the commanded transaction aborts. Reads, initialization and the following page's Worker are real and unaffected.
      transform(code, id) {
        if (!id.split('?')[0].endsWith('/why/api/worker.ts')) return;
        return `let injectedAbort = false, armed = false;
          addEventListener('message', e => {
            if (e.data.testAbortReplacement) { armed = true; e.ports[0].postMessage(true); e.stopImmediatePropagation(); }
            else if (armed && (e.data.batch ?? [e.data]).some(c => c.name === 'repo_replace_kind')) {
              armed = false; injectedAbort = true;
            }
          });
          const realTransaction = IDBDatabase.prototype.transaction;
          IDBDatabase.prototype.transaction = function(...args) {
            const tx = realTransaction.apply(this, args);
            if (injectedAbort && args[1] === 'readwrite') { injectedAbort = false; queueMicrotask(() => tx.abort()); }
            return tx;
          };\n` + code;
      },
      configureServer(s) { s.middlewares.use('/writeback-fixture', (_req, res) => {
        res.writeHead(200, {'content-type': 'text/html'}).end('<!doctype html><title>Prompt writeback</title>');
      }); },
    }]});
  await server.listen();
  const addr = server.httpServer?.address();
  if (!addr || typeof addr === 'string') throw Error('no fixture address');
  origin = 'http://127.0.0.1:' + addr.port;
});
test.afterAll(async () => { await server?.close(); });

for (const direction of ['file-to-dir', 'dir-to-file'] as const) for (const abort of [false, true]) {
  test(`Prompt ${direction}: ${abort ? 'transaction abort keeps original, fresh Worker replays' : 'immediate reload keeps replacement'}`, async ({page}) => {
    await page.goto(origin + '/writeback-fixture');
    const before = await page.evaluate(async ({direction, abort}) => {
      const workers: Worker[] = [], Original = Worker;
      window.Worker = class extends Original {
        constructor(u: string | URL, opt?: WorkerOptions) {
          super(u, opt); if (String(u).includes('/why/api/worker.ts')) workers.push(this);
        }
      };
      const load = (path: string) => import(path);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      const {WriteBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
      const {Vfs, Mirror} = await load('/ricebox/sods/runtime/linux.ts') as typeof import('../../../ricebox/sods/runtime/linux.ts');
      const v = new Vfs(), path = 'nested/item', guest = '/repo/' + path, enc = new TextEncoder();
      const originalPath = direction === 'file-to-dir' ? path : path + '/sub/old';
      await store.create('fixture', 'empty');
      await store.put('fixture', originalPath, enc.encode('original'));
      v.writeFile('/repo/' + originalPath, 'original');
      for (const name of ['edit', 'remove']) {
        await store.put('fixture', name, enc.encode('before')); v.writeFile('/repo/' + name, 'before');
      }
      const mirror = new Mirror(v, '/repo');
      v.dir('/repo/nested').entries.delete('item');
      if (direction === 'file-to-dir') { v.mkdirp(guest + '/empty'); v.writeFile(guest + '/sub/new', new Uint8Array([128, 10, 255])); }
      else { v.writeFile(guest, 'replacement'); }
      v.writeFile('/repo/create', 'created'); v.writeFile('/repo/edit', 'edited');
      if (!abort) v.dir('/repo').entries.delete('remove');
      if (abort) {
        if (!workers.length) throw Error('core Worker was not captured');
        for (const worker of workers) {
          const channel = new MessageChannel(), ready = new Promise<void>(ok => { channel.port1.onmessage = () => ok(); });
          worker.postMessage({testAbortReplacement: true}, [channel.port2]); await ready; channel.port1.close();
        }
      }
      const changes = mirror.changes();
      if (!changes) throw Error('expected guest changes');
      const receipt = await new WriteBack('fixture', 'prompt', () => {}).write(changes);
      const journals = Object.keys(sessionStorage).filter(k => k.startsWith('why.os.writeback.'));
      return {accepted: receipt.storeAccepted, old: abort ? (await store.read('fixture', originalPath)).text : null,
        journals: journals.length, removed: changes.removed};
    }, {direction, abort});
    expect(before.accepted).toBe(!abort);
    expect(before.journals).toBe(abort ? 1 : 0);
    if (abort) expect(before.old).toBe('original');
    expect(before.removed).toContain('nested/item');
    if (direction === 'dir-to-file') expect(before.removed).toContain('nested/item/sub/old');
    await page.reload();
    const after = await page.evaluate(async direction => {
      const load = (path: string) => import(path);
      const {writeLeftBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      await writeLeftBack();
      const root = 'nested/item';
      const replacement = direction === 'file-to-dir'
        ? {children: (await store.tree('fixture', root)).map(e => e.name).sort(), bytes: [...await store.bytes('fixture', root + '/sub/new')]}
        : (await store.read('fixture', root)).text;
      return {replacement, create: (await store.read('fixture', 'create')).text, edit: (await store.read('fixture', 'edit')).text,
        removed: !(await store.tree('fixture', '')).some(e => e.name === 'remove'),
        journals: Object.keys(sessionStorage).filter(k => k.startsWith('why.os.writeback.')).length};
    }, direction);
    expect(after).toEqual({replacement: direction === 'file-to-dir' ? {children: ['empty', 'sub'], bytes: [128, 10, 255]} : 'replacement',
      create: 'created', edit: 'edited', removed: !abort, journals: 0});
  });
}
