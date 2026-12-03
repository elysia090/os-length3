// The host's file view reads the same authenticated namespace as the guest,
// without starting a kernel, loading a whole archive or following symlinks.
import {ACTIVATION_MAX, readLaunch, readPublishedActivation, seedBody, type PublishedActivation} from '../format/activation.ts';
import {absolutePath, pagePath, readNamespacePage, type Page, type PageRef, type Row} from '../format/namespace.ts';
import {digest, download} from './download.ts';
import type {TreeEntry} from './directory-tree.ts';

export async function publishedDirectory(activation: PublishedActivation, base: string,
                                         get: typeof fetch = fetch) {
  const pin = readPublishedActivation(activation), encoder = new TextEncoder(), body = encoder.encode(pin.body);
  if (body.length > ACTIVATION_MAX || await digest(body) !== pin.sha256) throw new Error('Bad published bootstrap digest');
  const launch = readLaunch(pin.body), {root} = launch;
  const pages = new Map<string, {size: number; value: Promise<Page>}>();
  function page(ref: PageRef): Promise<Page> {
    const prior = pages.get(ref.sha256);
    if (prior) {
      if (prior.size !== ref.size) throw new Error('Conflicting published page size');
      return prior.value;
    }
    const value = (async () => {
      const embedded = seedBody(launch.seed, ref);
      if (embedded === undefined) return readNamespacePage(await download(new URL(pagePath(ref), base).href, ref,
        undefined, {fetch: get, maxBytes: ref.size, retainPartial: false}));
      const bytes = encoder.encode(embedded);
      if (bytes.byteLength !== ref.size || await digest(bytes) !== ref.sha256) throw new Error('Bad published page digest');
      return readNamespacePage(bytes);
    })().catch(error => { if (pages.get(ref.sha256)?.value === value) pages.delete(ref.sha256); throw error; });
    pages.set(ref.sha256, {size: ref.size, value});
    return value;
  }
  async function find(ref: PageRef | null, key: string): Promise<Row | undefined> {
    for (let depth = 0; ref; depth++) {
      if (depth >= 64) throw new Error('Published tree depth exceeded');
      const node = await page(ref);
      if ('rows' in node) return node.rows.find(row => row.name === key);
      ref = node.branches.find(child => child.lo <= key && key <= child.hi)?.ref ?? null;
    }
  }
  async function* rows(ref: PageRef | null, depth = 0): AsyncGenerator<Row> {
    if (!ref) return;
    if (depth >= 64) throw new Error('Published tree depth exceeded');
    const node = await page(ref);
    if ('rows' in node) yield* node.rows;
    else for (const child of node.branches) yield* rows(child.ref, depth + 1);
  }
  async function list(path: string): Promise<TreeEntry[]> {
    if (!absolutePath(path)) throw new Error('Invalid system directory path');
    let ref = root.tree.page;
    if (path !== '/') for (const part of path.slice(1).split('/')) {
      const entry = await find(ref, part);
      if (entry?.kind !== 'd') return [];
      ref = entry.page;
    }
    const result: TreeEntry[] = [];
    for await (const entry of rows(ref)) {
      const name = entry.name, p = (path === '/' ? '' : path) + '/' + name;
      if (entry.kind === 'd') result.push({name, path: p, kind: 'dir'});
      else if (entry.kind === 'l') result.push({name, path: p, kind: 'link', target: entry.target});
      else if (entry.kind === 'f') result.push({name, path: p, kind: 'file', size: entry.size});
      else throw new Error('Fingerprint row is not part of the system tree');
    }
    return result.sort((a,b) => a.name.localeCompare(b.name));
  }
  return {list, release: root.release};
}
