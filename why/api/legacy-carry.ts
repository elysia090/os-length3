import {asked, importPristineVolume, whole, type Layout} from './indexeddb.ts';

// Root3 v2 used the database name as its exclusive writer lock, and always opened at the explicit version 2.
const OLD = 'root3-core', OLD_VERSION = 2, RETIRED = OLD_VERSION + 1;

/** Move the known legacy volume once. A failed or unverifiable retirement leaves it available for recovery. */
export async function carryLegacyVolume(db: IDBDatabase, layout: Layout,
  factory: Pick<IDBFactory, 'databases' | 'open' | 'deleteDatabase'>, locks: LockManager | undefined,
  changed: () => void, warn: (message: string, error?: unknown) => void = console.warn): Promise<void> {
  if (!(await factory.databases?.())?.some(({name, version}) => name === OLD && version === OLD_VERSION)) return;
  const meta = db.transaction(layout.meta);
  if (await whole(meta, meta.objectStore(layout.meta).get(layout.generation)) !== undefined) return;

  const waiting = Promise.withResolvers<void>();
  const blocked = () => {
    warn('why: the previous copy is still open in another tab; close that tab to finish moving it');
    waiting.resolve(); // The imported volume can open, but the retirement task still owns both locks.
  };
  const carry = async (retire: boolean) => {
    const receipt = await importPristineVolume(db, layout, async () => {
      const request = factory.open(OLD);
      request.onupgradeneeded = () => request.transaction?.abort(); // Never recreate a missing legacy volume.
      const source = await asked(request);
      if (source.version === OLD_VERSION) return source;
      source.close();
      return null;
    }, retire);
    if (!receipt) return;
    changed();
    if (!retire || !receipt.accounted) return;
    try {
      // The retained historical lock covers the copy and the fence. The schema fence outlives this Worker:
      // any Root3 writer reopening at version 2 after our death fails before a queued deletion can lose its write.
      const freeze = factory.open(OLD, RETIRED);
      let upgraded = false;
      freeze.onblocked = blocked;
      freeze.onupgradeneeded = (event) => {
        if (event.oldVersion === OLD_VERSION) upgraded = true;
        else freeze.transaction?.abort();
      };
      (await asked(freeze)).close();
      if (!upgraded) return; // Never delete an already-retired or recreated volume without this adoption's fence.
      const remove = factory.deleteDatabase(OLD);
      remove.onblocked = blocked;
      await asked(remove);
    } catch (error) {
      warn('why: the legacy copy was moved but could not be retired', error);
    }
  };
  if (!locks) return carry(false); // The snapshot can be copied, but we cannot prove the old writers are stopped.
  const retirement = locks.request(`${db.name}:carry`, () => locks.request(OLD, () => carry(true)));
  await Promise.race([retirement, waiting.promise]);
}
