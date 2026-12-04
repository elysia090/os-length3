import type {Page} from '@playwright/test';

/** Move the app's real stored repo to an idle v2 Root3 volume within this browser origin. */
export async function seedLegacyHome(page: Page) {
  // Off the app (a file of its origin that starts nothing), what is kept is put where a build named root3 kept it:
  // the core's files (IndexedDB root3-core) and the pages' notes (localStorage root3.…).
  await page.goto('/boot.js');
  await page.evaluate(async () => {
    const asked = <T,>(r: IDBRequest<T>) => new Promise<T>((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
    const now = await asked(indexedDB.open('why-core'));
    const before = await new Promise<IDBDatabase>((ok, no) => {
      const r = indexedDB.open('root3-core', now.version);
      r.onupgradeneeded = () => { for (const [store, by] of [['nodes', 'path'], ['meta', null], ['data', 'path']] as const) r.result.createObjectStore(store, by ? {keyPath: by} : undefined); };
      r.onsuccess = () => ok(r.result);
      r.onerror = () => no(r.error);
    });
    for (const store of ['nodes', 'data', 'meta']) {
      const from = now.transaction(store).objectStore(store);
      const [keys, values] = await Promise.all([asked(from.getAllKeys()), asked(from.getAll())]);
      const tx = before.transaction(store, 'readwrite');
      keys.forEach((k, i) => (store === 'meta' ? tx.objectStore(store).put(values[i], k) : tx.objectStore(store).put(values[i])));
      await new Promise<void>((ok, no) => { tx.oncomplete = () => ok(); tx.onerror = () => no(tx.error); });
    }
    now.close();
    before.close();
    await asked(indexedDB.deleteDatabase('why-core'));
    for (const k of Object.keys(localStorage)) {
      if (!k.startsWith('why.')) continue;
      localStorage.setItem(`root3.${k.slice('why.'.length)}`, localStorage.getItem(k)!);
      localStorage.removeItem(k);
    }
  });
}

export function legacyHomeState(page: Page) {
  return page.evaluate(async () => ({
    kept: (await indexedDB.databases()).map((d) => d.name).sort(),
    before: Object.keys(localStorage).filter((k) => k.startsWith('root3.')),
    repo: localStorage.getItem('why.os.repo'),
  }));
}
