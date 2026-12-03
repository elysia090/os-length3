// The published namespace is a content-addressed tree of bounded pages. The
// producer, not a Prompt, establishes order, inode aliases and pack extents.
import {aotFraming} from './aot-frames.ts';
import {blobAsset, type Blob, type ExecutableArtifact, type StoredBlob} from './manifest.ts';

export const PAGE_WIDTH = 16;
export const PAGE_MAX_BYTES = 1 << 20;
const decoder = new TextDecoder('utf-8', {fatal: true});
const hex = (x: unknown): x is string => typeof x === 'string' && /^[a-f0-9]{64}$/.test(x);
const uint = (x: unknown): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= 0;
const fail = (reason: string): never => { throw new Error('Invalid published namespace: ' + reason); };
const record = (x: unknown): x is Record<string, unknown> => !!x && typeof x === 'object' && !Array.isArray(x);
export const component = (x: unknown): x is string =>
  typeof x === 'string' && x.length > 0 && x.length <= 4096 && x !== '.' && x !== '..' && !/[\/\0]/.test(x);
export function absolutePath(path: unknown): path is string {
  return typeof path === 'string' && path.startsWith('/') && path.length <= 4096 &&
    (path === '/' || path.slice(1).split('/').every(component));
}

export interface PageRef { sha256: string; size: number }
export function pageRef(value: unknown): PageRef {
  if (!record(value) || !hex(value.sha256) || !uint(value.size) || value.size === 0 || value.size > PAGE_MAX_BYTES) return fail('page reference');
  return {sha256: value.sha256, size: value.size};
}
export const pagePath = (ref: PageRef) => 'namespace/' + ref.sha256 + '.json';
export interface DirRow {
  name: string;
  kind: 'd';
  mode: number;
  count: number;
  nlink: number;
  page: PageRef | null;
}
export interface LinkRow { name: string; kind: 'l'; target: string }
export interface PackedMember {
  pack: string;
  packBytes: number;
  count: number;
  ordinal: number;
  at: number;
  len: number;
  sha256: string;
  raw: boolean;
}
export interface FileRow {
  name: string;
  kind: 'f';
  // Physical member identity. Only a collision across logical package slots
  // needs a discriminator; the canonical executable's group keeps no suffix.
  origin: string;
  slot?: number;
  nlink: number;
  mode: number;
  size: number;
  member: PackedMember | null;
  executable?: ExecutableArtifact;
}
export type NameRow = DirRow | LinkRow | FileRow;
export interface FingerprintRow { name: string; kind: 'h'; digests: readonly string[] }
export type Row = NameRow | FingerprintRow;
export type Page = {v: 1; rows: readonly Row[]} | {v: 1; branches: readonly {lo: string; hi: string; ref: PageRef}[]};

export interface PublishedNamespace {
  v: 1 | 2;
  generation: string;
  release: {sha256: string; version: string; name: string; bytes: number; file: string; root: {name: string; profile: string}};
  maker: StoredBlob;
  translator: Blob & {name?: string; version?: string};
  tree: DirRow;
  // A separate indexed set checked only when the guest presents generated ELF.
  fingerprints: PageRef | null;
}
export const bootPath = 'ricebox-boot.json';

function mode(x: unknown): x is number { return uint(x) && x <= 0o7777; }
function dir(x: Record<string, unknown>): DirRow {
  if (x.kind !== 'd' || !mode(x.mode) || !uint(x.count) || !uint(x.nlink) || x.nlink < 2 ||
      x.nlink - 2 > x.count || (x.page === null) !== (x.count === 0)) return fail('directory row');
  return {name: x.name as string, kind: 'd', mode: x.mode, count: x.count,
    nlink: x.nlink, page: x.page === null ? null : pageRef(x.page)};
}
function member(v: unknown, size: number): PackedMember {
  if (!record(v) || typeof v.pack !== 'string' || !/^[0-9a-f]{64}\.pack$/.test(v.pack) ||
      !uint(v.packBytes) || !uint(v.count) || v.count > Math.floor(v.packBytes / 32) ||
      !uint(v.ordinal) || v.ordinal >= v.count || !uint(v.at) || v.at < 32 * v.count ||
      !uint(v.len) || !v.len || v.at > v.packBytes || v.len > v.packBytes - v.at ||
      !hex(v.sha256) || typeof v.raw !== 'boolean' || (v.raw && size !== v.len)) return fail('pack member');
  return v as unknown as PackedMember;
}
export function namespaceExecutable(value: unknown): ExecutableArtifact {
  if (!record(value) || !absolutePath(value.path) || value.path === '/' || !hex(value.sha256) ||
      !record(value.association) || value.association.version !== 1 || value.association.mode !== 'whole' ||
      typeof value.association.origin !== 'string' || !/^[0-9a-f]{64}_[0-9]+_[0-9]+$/.test(value.association.origin) ||
      value.association.sourceSha256 !== value.sha256 || !uint(value.association.sourceBytes) ||
      !value.association.sourceBytes || !record(value.wasm) || !uint(value.wasm.bytes) || value.wasm.bytes < 8 || 'elf' in value) {
    return fail('executable');
  }
  blobAsset(value.wasm);
  aotFraming(value.wasm as unknown as ExecutableArtifact['wasm']);
  return value as unknown as ExecutableArtifact;
}
function row(v: unknown): Row {
  if (!record(v) || !component(v.name)) return fail('name');
  if (v.kind === 'd') return dir(v);
  if (v.kind === 'l' && typeof v.target === 'string' && !!v.target && !v.target.includes('\0')) {
    return {name: v.name, kind: 'l', target: v.target};
  }
  if (v.kind === 'h' && /^[1-9][0-9]*$/.test(v.name) && Array.isArray(v.digests) && v.digests.length) {
    let last = '';
    for (const digest of v.digests) {
      if (!hex(digest) || digest <= last) return fail('fingerprint order');
      last = digest;
    }
    return {name: v.name, kind: 'h', digests: v.digests as string[]};
  }
  if (v.kind !== 'f' || typeof v.origin !== 'string' || !mode(v.mode) || !uint(v.size) || !uint(v.nlink) || !v.nlink) return fail('file row');
  const stored = v.member === null && v.size === 0 ? null : member(v.member, v.size);
  if (stored ? v.origin !== stored.pack.slice(0,-5) + '_' + stored.at + '_' + stored.len :
      !hex(v.origin) || v.nlink !== 1) return fail('inode origin');
  const slot = v.slot;
  if (slot !== undefined && (!stored || !uint(slot))) return fail('inode slot');
  const executable = v.executable === undefined ? undefined : namespaceExecutable(v.executable);
  if (executable && (slot !== undefined || !stored || executable.association!.origin !== v.origin || executable.association!.sourceBytes !== v.size)) return fail('source association');
  return {name: v.name, kind: 'f', origin: v.origin, mode: v.mode, size: v.size, nlink: v.nlink, member: stored,
    ...(slot !== undefined && {slot}), ...(executable && {executable})};
}
export function readNamespacePage(bytes: Uint8Array): Page {
  if (bytes.byteLength === 0 || bytes.byteLength > PAGE_MAX_BYTES) return fail('page length');
  const value: unknown = JSON.parse(decoder.decode(bytes));
  if (!record(value) || value.v !== 1) return fail('page version');
  if (Array.isArray(value.rows) && !('branches' in value) && value.rows.length && value.rows.length <= PAGE_WIDTH) {
    const rows: Row[] = [];
    let last = '';
    for (const x of value.rows) {
      const entry = row(x);
      if (entry.name <= last) return fail('leaf order');
      rows.push(entry); last = entry.name;
    }
    return {v: 1, rows};
  }
  if (!Array.isArray(value.branches) || 'rows' in value || value.branches.length < 2 || value.branches.length > PAGE_WIDTH) return fail('branch width');
  let end = '';
  const branches = value.branches.map((x: unknown) => {
    if (!record(x) || !component(x.lo) || !component(x.hi) || x.lo <= end || x.hi < x.lo) return fail('branch order');
    end = x.hi;
    return {lo: x.lo, hi: x.hi, ref: pageRef(x.ref)};
  });
  return {v: 1, branches};
}

export function readPublishedNamespace(value: unknown): PublishedNamespace {
  if (!record(value) || (value.v !== 1 && value.v !== 2) || !hex(value.generation) || !record(value.release) || !hex(value.release.sha256) ||
      typeof value.release.name !== 'string' || typeof value.release.version !== 'string' || !uint(value.release.bytes) ||
      typeof value.release.file !== 'string' || !record(value.release.root) ||
      typeof value.release.root.name !== 'string' || typeof value.release.root.profile !== 'string' ||
      !record(value.tree) || value.tree.name !== '/' || !record(value.translator) ||
      !uint(value.translator.bytes) || value.translator.bytes < 8) return fail('boot root');
  blobAsset(value.maker); blobAsset(value.translator);
  return {v: value.v, generation: value.generation, release: value.release as unknown as PublishedNamespace['release'],
    maker: value.maker as unknown as StoredBlob, translator: value.translator as unknown as PublishedNamespace['translator'],
    tree: dir(value.tree), fingerprints: value.fingerprints === null ? null : pageRef(value.fingerprints)};
}

/** Page transport supplies already authenticated, exact bytes. Failure is
 * thrown, never interpreted as a negative lookup. This has no global walk. */
export class NamespaceIndex {
  readonly #verified = new Map<string, {size: number; page: Page}>();
  readonly #source: (ref: PageRef) => Uint8Array;
  constructor(source: (ref: PageRef) => Uint8Array) { this.#source = source; }
  #page(ref: PageRef): Page {
    const cached = this.#verified.get(ref.sha256);
    if (cached) {
      if (cached.size !== ref.size) return fail('rebound page size');
      return cached.page;
    }
    const bytes = this.#source(ref);
    if (bytes.byteLength !== ref.size) return fail('metadata transport length');
    const page = readNamespacePage(bytes);
    this.#verified.set(ref.sha256, {size: ref.size, page});
    return page;
  }
  find(ref: PageRef | null, key: string): Row | undefined {
    for (let depth = 0; ref; depth++) {
      if (depth >= 64) return fail('tree depth');
      const page = this.#page(ref);
      if ('rows' in page) {
        const i = lower(page.rows, x => x.name >= key), row = page.rows[i];
        return row?.name === key ? row : undefined;
      }
      const i = lower(page.branches, x => x.hi >= key), branch = page.branches[i];
      if (!branch || branch.lo > key) return;
      ref = branch.ref;
    }
  }
  *rows(ref: PageRef | null, after?: string, depth = 0): IterableIterator<Row> {
    if (!ref) return;
    if (depth >= 64) return fail('tree depth');
    const page = this.#page(ref);
    if ('rows' in page) {
      const first = after === undefined ? 0 : lower(page.rows, x => x.name > after);
      for (let i = first; i < page.rows.length; i++) yield page.rows[i]!;
    } else for (const branch of page.branches) if (after === undefined || branch.hi > after) {
      yield* this.rows(branch.ref, after, depth + 1);
    }
  }
}
function lower<T>(rows: readonly T[], matches: (row: T) => boolean): number {
  let l = 0, r = rows.length;
  while (l < r) {
    const m = l + ((r - l) >> 1);
    if (matches(rows[m]!)) r = m; else l = m + 1;
  }
  return l;
}
