// Index the already verified release once when producing its published site.
// This path (and the old archive index it reads) never runs in a guest owner.
import {sha256} from '../host/node/hash.ts';
import {guestLinkPath} from './local.ts';
import {entriesOf, LINE} from '../format/pack.ts';
import {webExecutableSources} from '../format/executable-source.ts';
import {absolutePath, PAGE_WIDTH, pagePath, readNamespacePage, readPublishedNamespace,
  type DirRow, type FileRow, type LinkRow, type Page, type PageRef, type PublishedNamespace, type Row} from '../format/namespace.ts';
import type {About, Index} from '../format/manifest.ts';

const fail = (reason: string): never => { throw new Error('Cannot index published root: ' + reason); };
const modeOk = (x: number) => Number.isSafeInteger(x) && x >= 0 && x <= 0o7777;
type Made = Directory | LinkRow | FileRow;
interface Directory { kind: 'd'; name: string; mode: number; names: Map<string, Made> }
const directory = (name: string): Directory => ({kind: 'd', name, mode: 0o755, names: new Map()});

export function buildPublishedNamespace(about: About, index: Index,
    read: (pack: string, at: number, len: number) => Uint8Array,
    write: (path: string, bytes: Buffer) => void) {
  if (!index.execution || index.codec !== 'zstd' || index.sha256 !== about.sha256 || index.version !== about.version) return fail('release identity');
  const root = directory('/');
  function place(path: string): [Directory, string] {
    if (!absolutePath(path) || path === '/') return fail('noncanonical path');
    const parts = path.slice(1).split('/'), name = parts.pop()!;
    let dir = root;
    for (const name of parts) {
      let item = dir.names.get(name);
      if (!item) dir.names.set(name, item = directory(name));
      if (item.kind !== 'd') return fail('non-directory ancestor');
      dir = item;
    }
    return [dir, name];
  }
  // The former mount used the same dirs/links/files precedence. Conflicting
  // file identities are rejected here, not sent to a browser to reconcile.
  for (const {path, mode} of index.dirs) {
    if (!modeOk(mode)) return fail('directory mode');
    if (path === '/') { root.mode = mode; continue; }
    const [parent, name] = place(path);
    let entry = parent.names.get(name);
    if (!entry) parent.names.set(name, entry = directory(name));
    if (entry.kind !== 'd') return fail('directory conflict');
    entry.mode = mode;
  }
  for (const {path, target} of index.links) {
    const [parent, name] = place(path);
    if (parent.names.has(name) || !target || target.includes('\0')) return fail('link conflict');
    parent.names.set(name, {kind: 'l', name, target});
  }

  const entries = entriesOf(index), tables: Uint8Array[] = [];
  for (const [i, pack] of index.packs.entries()) {
    const count = entries[i]!.size, bytes = read(pack.name, 0, count * LINE);
    if (bytes.byteLength !== count * LINE || sha256(bytes) + '.pack' !== pack.name) return fail('pack table');
    let at = count * LINE;
    for (const [stored, {len}] of entries[i]!) {
      if (at !== stored || len < 1 || !Number.isSafeInteger(len) || len > pack.bytes - at) return fail('pack extent');
      at += len;
    }
    if (at !== pack.bytes) return fail('pack length');
    tables.push(bytes);
  }
  const programs = webExecutableSources(index), owners = new Map<string, number>();
  // mountPack keys nonempty hardlinks by logical slot and extent, not by
  // the content-addressed physical pack. The checked table fixes len at at.
  const aliases = index.packs.map(() => new Map<number, FileRow[]>());
  for (const file of index.files) {
    const {path, mode, size, pack: pi, at, len, raw = false} = file;
    const [parent, name] = place(path);
    if (parent.names.has(name) || !modeOk(mode) || !Number.isSafeInteger(size) || size < 0 || (!len && (size || at))) return fail('file entry');
    const pack = index.packs[pi];
    if (!pack) return fail('file pack');
    const hit = entries[pi]!.get(at);
    if (len && (!hit || hit.len !== len || !size || raw && size !== len)) return fail('file extent');
    const origin = len ? pack.name.slice(0, -5) + '_' + at + '_' + len : sha256(Buffer.from(path));
    const member = len ? {pack: pack.name, packBytes: pack.bytes, count: entries[pi]!.size, ordinal: hit!.line,
      at, len, sha256: Buffer.from(tables[pi]!.subarray(hit!.line * LINE, (hit!.line+1) * LINE)).toString('hex'), raw} : null;
    const row: FileRow = {name, kind: 'f', origin, nlink: 1, mode, size, member};
    if (len) {
      const slot = aliases[pi]!, same = slot.get(at);
      if (same) {
        const first = same[0]!;
        if (first.mode !== mode || first.size !== size || first.member?.raw !== raw) return fail('hardlink metadata');
        same.push(row);
      } else slot.set(at, [row]);
      // Keep the released executable's physical origin on its exact
      // canonical inode, even when that slot is not encountered first.
      if (!owners.has(origin) || programs.get(origin)?.program.path === path) owners.set(origin, pi);
    }
    parent.names.set(name, row);
  }
  // An older reader must reject this namespace instead of silently merging
  // duplicate slots. Ordinary releases keep exactly the original wire bytes.
  let version: PublishedNamespace['v'] = 1;
  for (const [pi, slot] of aliases.entries()) for (const group of slot.values()) {
    const origin = group[0]!.origin, primary = owners.get(origin) === pi;
    const executable = primary ? programs.get(origin)?.program : undefined;
    for (const row of group) {
      row.nlink = group.length;
      if (!primary) { version = 2; row.slot = pi; }
      if (executable) row.executable = executable;
    }
  }
  // The overlay mounts its own kernel devices at /dev. Do not stage a
  // release whose archive supplies a second, ambiguous device namespace.
  const dev = root.names.get('dev');
  if (dev && (dev.kind !== 'd' || dev.names.size)) return fail('/dev must be an empty mountpoint');

  const emitted = new Set<string>();
  function save(page: Page): PageRef {
    const body = Buffer.from(JSON.stringify(page)), ref = {sha256: sha256(body), size: body.length};
    // Validate what we emit, not only the shape of the in-memory builder.
    readNamespacePage(body);
    if (!emitted.has(ref.sha256)) { emitted.add(ref.sha256); write(pagePath(ref), body); }
    return ref;
  }
  function pages(rows: Row[]): PageRef | null {
    if (!rows.length) return null;
    rows.sort((a,b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
    let level: {lo: string; hi: string; ref: PageRef}[] = [];
    for (let i = 0; i < rows.length; i += PAGE_WIDTH) {
      const chunk = rows.slice(i, i + PAGE_WIDTH);
      level.push({lo: chunk[0]!.name, hi: chunk.at(-1)!.name, ref: save({v: 1, rows: chunk})});
    }
    while (level.length > 1) {
      const next: typeof level = [];
      for (let i = 0; i < level.length; i += PAGE_WIDTH) {
        const branches = level.slice(i, i + PAGE_WIDTH);
        next.push(branches.length === 1 ? branches[0]! :
          {lo: branches[0]!.lo, hi: branches.at(-1)!.hi, ref: save({v: 1, branches})});
      }
      level = next;
    }
    return level[0]!.ref;
  }
  function finish(dir: Directory): DirRow {
    let nlink = 2;
    const rows = [...dir.names.values()].map(entry => {
      if (entry.kind !== 'd') return entry;
      nlink++;
      return finish(entry);
    });
    return {name: dir.name, kind: 'd', mode: dir.mode, count: rows.length, nlink, page: pages(rows)};
  }
  const sizes = new Map<number, Set<string>>();
  for (const {source} of programs.values()) {
    let saved = sizes.get(source.size);
    if (!saved) sizes.set(source.size, saved = new Set());
    saved.add(source.sha256);
  }
  const tree = finish(root), release = {name: about.name, version: about.version, sha256: about.sha256,
    file: about.file, bytes: about.bytes, root: about.root};
  const namespace: PublishedNamespace = {v: version, generation: about.index.sha256, release, maker: index.execution.maker,
    translator: index.translator, tree, fingerprints: pages([...sizes].map(([size, digests]) =>
      ({name: String(size), kind: 'h', digests: [...digests].sort()})))};
  readPublishedNamespace(namespace);
  return {namespace, programs, pages: emitted.size};
}

/** Embeds only the invariant launch's authenticated lookup spines. A
 * user-supplied rc/overlay lookup has the same authenticated demand path. */
export async function launchPublished(namespace: PublishedNamespace, program: string, argv0: string,
    first: import('../format/manifest.ts').ExecutableArtifact | null, readPage: (path: string) => Buffer,
    execProfile?: import('../format/activation.ts').IndexedExecutionProfile) {
  const {NamespaceIndex} = await import('../format/namespace.ts');
  const {ACTIVATION_MAX, readLaunch} = await import('../format/activation.ts');
  const seed: Record<string, string> = {};
  const index = new NamespaceIndex(ref => {
    const bytes = readPage(pagePath(ref));
    if (bytes.length !== ref.size || sha256(bytes) !== ref.sha256) return fail('bootstrap page digest');
    seed[ref.sha256] = bytes.toString('utf8');
    return bytes;
  });
  function spine(path: string): void {
    for (let depth = 0; depth <= 40; depth++) {
      const parts = path.slice(1).split('/');
      let page = namespace.tree.page, alias: string | undefined;
      for (const [i, part] of parts.entries()) {
        const row = index.find(page, part);
        if (row?.kind === 'l') {
          alias = guestLinkPath('/' + parts.slice(0, i + 1).join('/'), row.target, parts.slice(i + 1));
          break;
        }
        if (row?.kind !== 'd') return;
        page = row.page;
      }
      if (!alias) return;
      path = alias;
    }
    return fail('bootstrap symlink depth');
  }
  for (const path of ['/dev','/tmp','/root','/proc','/sys','/etc','/run/box/muk',program,argv0]) spine(path);
  const body = JSON.stringify({root: namespace, program, first, seed, ...(execProfile !== undefined && {execProfile})});
  const bytes = Buffer.from(body);
  if (bytes.length > ACTIVATION_MAX) return fail('bootstrap metadata budget');
  readLaunch(body);
  return {version: 2 as const, sha256: sha256(bytes), body};
}
