import {expect, test} from './fixtures.ts';
import {legacyHomeState, seedLegacyHome} from './fixtures/legacy-home.ts';

test('a live v2 tab delays retirement without hiding its committed repo from Home', async ({app}) => {
  const repo = 'legacy-live', before = 'file before the older writer\n', kept = 'last acknowledged v2 write\n';
  await app.newRepo.make(repo);
  await app.newRepo.openInForge();
  await app.forge.editFile('README.md', before);
  await seedLegacyHome(app.page);
  expect(await legacyHomeState(app.page)).toMatchObject({kept: ['root3-core'], repo: null});
  const oldPage = await app.page.context().newPage();
  try {
    await oldPage.goto('/boot.js');
    await oldPage.evaluate(async ({repo, kept}) => {
      const request = <T,>(r: IDBRequest<T>) => new Promise<T>((ok, no) => {
        r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error);
      });
      const open = indexedDB.open('root3-core', 2);
      open.onupgradeneeded = () => open.transaction?.abort();
      const db = await request(open);
      const witness = {close: () => db.close(), versions: [] as [number, number | null][]};
      Object.assign(globalThis, {oldVolume: witness});
      db.onversionchange = ({oldVersion, newVersion}) => { witness.versions.push([oldVersion, newVersion]); };
      // The test tab uses the historical database and writer lock, over Chromium's actual transactions.
      await navigator.locks.request('root3-core', async () => {
        const tx = db.transaction(['nodes', 'data', 'meta'], 'readwrite', {durability: 'strict'});
        const committed = new Promise<void>((ok, no) => {
          tx.oncomplete = () => ok(); tx.onabort = () => no(tx.error);
        });
        const path = '/data/repos/' + repo + '/README.md', nodes = tx.objectStore('nodes'), meta = tx.objectStore('meta');
        const [node, generation] = await Promise.all([request(nodes.get(path)), request(meta.get('generation'))]);
        if (node?.kind !== 'file' || typeof generation !== 'number') throw new Error('Expected a real v2 file and generation');
        const data = new TextEncoder().encode(kept);
        nodes.put({...node, size: data.byteLength});
        tx.objectStore('data').put({path, data});
        meta.put(generation + 1, 'generation');
        await committed;
      });
    }, {repo, kept});
    // Home must open from the committed destination while native IndexedDB keeps the v2 handle alive.
    await app.open();
    await app.forge.open(repo);
    await expect(app.forge.editor('README.md')).toHaveValue(kept);
    await expect.poll(() => oldPage.evaluate(() => (globalThis as typeof globalThis & {
      oldVolume: {versions: [number, number | null][]};
    }).oldVolume.versions)).toEqual([[2, 3]]);
    expect(await legacyHomeState(app.page)).toEqual({kept: ['root3-core', 'why-core'], before: [], repo});
    // Holding the retired source's schema upgrade must also hold the old writer lock.
    expect(await oldPage.evaluate(() => navigator.locks.request('root3-core', {ifAvailable: true}, lock => lock !== null))).toBe(false);
    await oldPage.evaluate(() => (globalThis as typeof globalThis & {oldVolume: {close: () => void}}).oldVolume.close());
    await expect.poll(() => legacyHomeState(app.page)).toEqual({kept: ['why-core'], before: [], repo});
    await app.open();
    await app.forge.open(repo);
    await expect(app.forge.editor('README.md')).toHaveValue(kept);
  } finally {
    await oldPage.close();
  }
});
