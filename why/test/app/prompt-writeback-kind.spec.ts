// Run the guest's TreeMirror and the Prompt's writeback adapter against the product's Rust/Wasm Worker and IndexedDB.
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
        return `let injectedAbort = false, armed = false, refused = [], lost = '', replies = new Set();
          const realPost = globalThis.postMessage.bind(globalThis);
          globalThis.postMessage = (m, ...rest) => {
            if ((m.batch ?? [m]).some(c => replies.has(c.id))) {
              for (const c of m.batch ?? [m]) replies.delete(c.id);
              return realPost({fixtureLostReply:true});
            }
            return realPost(m, ...rest);
          };
          addEventListener('message', e => {
            if (e.data.fixtureFaults) { refused = e.data.fixtureFaults; lost = e.data.fixtureLose || ''; e.stopImmediatePropagation(); }
            else if (e.data.testAbortReplacement) { armed = true; e.ports[0].postMessage(true); e.stopImmediatePropagation(); }
            else if (armed && (e.data.batch ?? [e.data]).some(c => c.name === 'repo_replace_kind')) {
              armed = false; injectedAbort = true;
            } else for (const c of e.data.batch ?? [e.data]) {
              const op = c.name + ':' + c.args?.path;
              if (refused.includes(op)) injectedAbort = true;
              if (lost === op) { replies.add(c.id); lost = ''; }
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
      const {FileTree} = await load('/ricebox/sods/src/sdk/tree.ts') as typeof import('../../../ricebox/sods/src/sdk/tree.ts');
      const {TreeMirror} = await load('/ricebox/distribution/runtime/guest-tree.ts') as typeof import('../../../ricebox/distribution/runtime/guest-tree.ts');
      const repo = new FileTree(), path = 'nested/item', enc = new TextEncoder();
      const originalPath = direction === 'file-to-dir' ? path : path + '/sub/old';
      await store.create('fixture', 'empty');
      await store.put('fixture', originalPath, enc.encode('original'));
      repo.put(originalPath, enc.encode('original'));
      for (const name of ['edit', 'remove']) {
        await store.put('fixture', name, enc.encode('before')); repo.put(name, enc.encode('before'));
      }
      const mirror = new TreeMirror(repo);
      repo.discard(path);
      if (direction === 'file-to-dir') { repo.directory(path + '/empty'); repo.put(path + '/sub/new', new Uint8Array([128, 10, 255])); }
      else repo.put(path, enc.encode('replacement'));
      repo.put('create', enc.encode('created')); repo.put('edit', enc.encode('edited'));
      repo.discard('remove');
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
      create: 'created', edit: 'edited', removed: true, journals: 0});
  });
}


test.describe('Prompt recovery receipts', () => {
  test.beforeEach(async ({page}) => {
    await page.addInitScript(() => {
      const Original = Worker;
      window.Worker = class extends Original {
        constructor(url: string | URL, options?: WorkerOptions) {
          super(url, options);
          if (!String(url).includes('/why/api/worker.ts')) return;
          const configure = () => this.postMessage({fixtureFaults: JSON.parse(localStorage.getItem('fixture-faults') || '[]'),
            fixtureLose: localStorage.getItem('fixture-lose') || ''});
          configure(); window.addEventListener('fixture-configure', configure);
          this.addEventListener('message', e => {
            if (!e.data?.fixtureLostReply) return;
            e.stopImmediatePropagation(); document.documentElement.dataset.reply = 'lost';
          });
        }
      };
    });
  });

  for (const command of ['repo_put', 'repo_mkdir', 'repo_remove'] as const) {
    test('a lost reply after ' + command + ' cannot roll back a later edit', async ({page, context}) => {
      await page.goto(origin + '/writeback-fixture');
      await page.evaluate(async name => {
        const load = (p: string) => import(p);
        const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
        const {WriteBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
        const enc = new TextEncoder();
        await store.create('fixture', 'empty');
        if (name !== 'repo_mkdir') await store.put('fixture', 'hot', enc.encode('before'));
        if (name === 'repo_remove') await store.put('fixture', 'tail', enc.encode('before'));
        localStorage.setItem('fixture-lose', name + ':hot'); window.dispatchEvent(new Event('fixture-configure'));
        const change = (path: string) => ({path, bytes: enc.encode('from prompt'), existed: false});
        void new WriteBack('fixture', 'test', () => {}).write({
          dirs: name === 'repo_mkdir' ? ['hot'] : [],
          files: name === 'repo_put' ? [change('hot'), change('tail')] : name === 'repo_mkdir' ? [change('tail')] : [],
          removed: name === 'repo_remove' ? ['hot', 'tail'] : [],
        });
      }, command);
      await expect(page.locator('html')).toHaveAttribute('data-reply', 'lost');
      // A second real tab acts after the disk commit but before the first tab can update sessionStorage.
      const peer = await context.newPage();
      await peer.goto(origin + '/writeback-fixture');
      await peer.evaluate(async name => {
        const load = (p: string) => import(p);
        const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
        if (name === 'repo_mkdir') await store.remove('fixture', 'hot');
        await store.put('fixture', 'hot', new TextEncoder().encode('newer peer edit'));
        localStorage.removeItem('fixture-lose');
      }, command);
      await peer.close(); await page.reload();
      const result = await page.evaluate(async name => {
        const load = (p: string) => import(p);
        const {writeLeftBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
        const {store, completedPromptWrites} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
        const keys = () => Object.keys(sessionStorage).filter(k => k.startsWith('why.os.writeback.'));
        const tag = JSON.parse(sessionStorage.getItem(keys()[0])!).journal;
        const receiptsBefore = await completedPromptWrites?.(tag, 'fixture') ?? [];
        await writeLeftBack();
        const tail = name === 'repo_remove' ? (await store.tree('fixture', '')).some(e => e.name === 'tail')
          : (await store.read('fixture', 'tail')).text;
        return {hot: (await store.read('fixture', 'hot')).text, tail, journals: keys().length, receiptsBefore,
          receiptsAfter: await completedPromptWrites?.(tag, 'fixture') ?? []};
      }, command);
      expect(result.hot).toBe('newer peer edit');
      expect(result).toEqual({hot: 'newer peer edit', tail: command === 'repo_remove' ? false : 'from prompt',
        journals: 0, receiptsBefore: [command + ':hot'], receiptsAfter: []});
    });
  }

  test('partial failures retain only refused paths on repeated reloads and expose a working Retry saving action', async ({page}) => {
    await page.goto(origin + '/writeback-fixture');
    const initial = await page.evaluate(async () => {
      const load = (p: string) => import(p);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      const {WriteBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
      const enc = new TextEncoder(), val = (path: string) => ({path, bytes: enc.encode('from prompt'), existed: false});
      await store.create('fixture', 'empty');
      for (const p of ['gone', 'failed-remove']) await store.put('fixture', p, enc.encode('before'));
      localStorage.setItem('fixture-faults', JSON.stringify(['repo_put:failed-put','repo_mkdir:failed-dir','repo_remove:failed-remove']));
      window.dispatchEvent(new Event('fixture-configure'));
      const receipt = await new WriteBack('fixture', 'shell', () => {}).write({
        dirs: ['failed-dir'], files: [val('done'), val('failed-put')], removed: ['gone', 'failed-remove']});
      const key = Object.keys(sessionStorage).find(k => k.startsWith('why.os.writeback.'))!;
      const kept = JSON.parse(sessionStorage.getItem(key)!);
      await store.put('fixture', 'done', enc.encode('newer'));
      await store.put('fixture', 'gone', enc.encode('recreated'));
      return {accepted: receipt.storeAccepted, dirs: kept.dirs, files: kept.files, removed: kept.removed};
    });
    expect(initial).toEqual({accepted: false, dirs: ['failed-dir'], files: [{path:'failed-put', b64:'ZnJvbSBwcm9tcHQ='}], removed:['failed-remove']});
    for (let i = 0; i < 2; i++) {
      await page.reload();
      await page.evaluate(async () => {
        const load = (p: string) => import(p);
        const {writeLeftBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
        const {afterPromptRecovery} = await load('/why/app/main/prompt-recovery.ts') as typeof import('../../app/main/prompt-recovery.ts');
        await afterPromptRecovery(writeLeftBack, async () => { document.documentElement.dataset.recovered = 'yes'; });
      });
      await expect(page.getByRole('alert')).toContainText('fixture');
      await expect(page.getByRole('button', {name:'Retry saving'})).toBeVisible();
      expect(await page.locator('html').getAttribute('data-recovered')).toBeNull();
    }
    await page.evaluate(() => { localStorage.removeItem('fixture-faults'); window.dispatchEvent(new Event('fixture-configure')); });
    await page.getByRole('button', {name:'Retry saving'}).click();
    await expect(page.locator('html')).toHaveAttribute('data-recovered', 'yes');
    await expect(page.getByRole('alert')).toHaveCount(0);
    const final = await page.evaluate(async () => {
      const load = (p: string) => import(p);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      const entries = await store.tree('fixture', '');
      return {done:(await store.read('fixture','done')).text, gone:(await store.read('fixture','gone')).text,
        put:(await store.read('fixture','failed-put')).text, dir:entries.find(e => e.name === 'failed-dir')?.kind,
        removed:!entries.some(e => e.name === 'failed-remove'),
        journals:Object.keys(sessionStorage).filter(k => k.startsWith('why.os.writeback.')).length};
    });
    expect(final).toEqual({done:'newer', gone:'recreated', put:'from prompt', dir:'dir', removed:true, journals:0});
  });
});

test.describe('Prompt writeback budget', () => {
  test('2,001 continuous one-byte saves reach IndexedDB in order and survive reload', async ({page}) => {
    test.setTimeout(180_000);
    await page.goto(origin + '/writeback-fixture');
    const received = await page.evaluate(async () => {
      const load = (path: string) => import(path);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      const {WriteBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
      await store.create('fixture', 'empty');
      const notes: string[] = [], back = new WriteBack('fixture', 'prompt', n => notes.push(n));
      const burst = Array.from({length:2001}, (_, i) => back.write({dirs:[],removed:[],
        files:[{path:'same.bin', existed:i !== 0, bytes:Uint8Array.of(i % 251)}]}));
      const countBeforeYield = Object.keys(sessionStorage).filter(k => k.startsWith('why.os.writeback.')).length;
      return {refused:(await Promise.all(burst)).filter(r => !r.storeAccepted).length, notes, countBeforeYield};
    });
    await page.reload();
    const final = await page.evaluate(async () => {
      const load = (path: string) => import(path);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      return [...await store.bytes('fixture', 'same.bin')];
    });
    expect({received, final}).toEqual({received:{refused:0, notes:[], countBeforeYield:2001}, final:[2000 % 251]});
  });

  test('a later small edit is in the reload journal before a blocked live queue drains', async ({page}) => {
    test.setTimeout(180_000);
    await page.goto(origin + '/writeback-fixture');
    await page.evaluate(async () => {
      const load = (path: string) => import(path);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      const {WriteBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
      await store.create('fixture', 'empty');
      const back = new WriteBack('fixture', 'prompt', () => {});
      // One genuine Mirror-shaped batch fills every resident file slot. It is still small enough
      // to be journaled. The edit to a path IN it must follow, not replace/reorder that batch.
      const files = Array.from({length:2000}, (_, i) => ({path:'f' + i, existed:false, bytes:Uint8Array.of(i % 251)}));
      void back.write({dirs:[],files,removed:[]});
      void back.write({dirs:[],files:[{path:'f0',existed:true,bytes:Uint8Array.of(219)}],removed:[]});
    });
    // No receipt was awaited. The replacement page opens a new real Wasm Worker over the same IDB.
    await page.reload();
    const result = await page.evaluate(async () => {
      const load = (path: string) => import(path);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      const {writeLeftBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
      await writeLeftBack();
      const files = (await store.tree('fixture', '')).map(e => e.name).sort();
      const expected = ['README.md', ...Array.from({length:2000}, (_, i) => 'f' + i)].sort();
      return {latest:[...await store.bytes('fixture', 'f0')], last:[...await store.bytes('fixture', 'f1999')],
        namesMatch:files.length === expected.length && files.every((n, i) => n === expected[i]), left:Object.keys(sessionStorage).filter(k => k.startsWith('why.os.writeback.')).length};
    });
    expect(result).toEqual({latest:[219], last:[1999 % 251], namesMatch:true, left:0});
  });

  test('33 MiB of updates to one MiB of live data keep the newest file across a fresh Worker', async ({page}) => {
    test.setTimeout(120_000);
    await page.goto(origin + '/writeback-fixture');
    const count = await page.evaluate(async () => {
      const load = (path: string) => import(path);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      const {WriteBack} = await load('/why/app/pages/bench/repo-copy.ts') as typeof import('../../app/pages/bench/repo-copy.ts');
      await store.create('fixture', 'empty');
      const back = new WriteBack('fixture', 'prompt', () => {}), b = new Uint8Array(1 << 20);
      let saved = 0;
      for (let i = 0; i < 33; ++i) {
        b[0] = i; b[b.length - 1] = 255 - i;
        if ((await back.write({dirs:[],removed:[],files:[{path:'long.bin',existed:i !== 0,bytes:b}]})).storeAccepted) ++saved;
      }
      return saved;
    });
    expect(count).toBe(33); await page.reload();
    const file = await page.evaluate(async () => {
      const load = (path: string) => import(path);
      const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
      const b = await store.bytes('fixture', 'long.bin');
      return [b.length, b[0], b[b.length - 1]];
    });
    expect(file).toEqual([1 << 20, 32, 223]);
  });
});
