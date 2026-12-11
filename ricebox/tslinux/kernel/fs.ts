// An in-memory POSIX tree: directories, regular files, symlinks and
// character devices. Files may be lazy: their bytes arrive from a loader
// (a host directory, an archive, browser storage) on first read.
import type {BoundSocket} from './socket-owner.ts';
import type {Pipe} from './fd.ts';
import {epoch, random} from '../../host/platform.ts';
import {DirOrder} from './dir-order.ts';

export const S_IFMT = 0o170000, S_IFDIR = 0o040000, S_IFREG = 0o100000, S_IFLNK = 0o120000, S_IFCHR = 0o020000, S_IFBLK = 0o060000,
  S_IFIFO = 0o010000, S_IFSOCK = 0o140000;

let inodes = 1;

/**
 * What a tree holds of its files' bytes that came from their loaders and can go back to them (unchanged since):
 * `files`, each still holding its bytes; and `keepers`, who keep some of those from going (a kernel with translations,
 * until it ends: the files they read). A tree's own (Vfs.loaded): one tree's files are not another's to count or to
 * let go, and a kernel on the same tree is asked before one of them goes.
 */
export interface Loaded { readonly files: Set<File>; readonly keepers: Set<{sources(): Iterable<File>}> }

/**
 * Every change to what a directory holds or to a file's bytes, counted, and how many files are mapped shared now. One
 * that compares what it saw before (mirror.ts) knows nothing changed while the count is the same and no file is mapped
 * (what is written through a mapping reaches its file only when it settles).
 */
export const counted = {changes: 0, mapped: 0, placed: 0};

/**
 * A directory's entries, each change counted. A directory put in knows where it lies (the directory it is in and its
 * name there), and one taken out, or written over, that it lies nowhere: so what holds a directory open can find where
 * it is now, however it or what is above it was renamed since (Vfs.where). Each such change is counted (`placed`).
 */
export class Entries extends Map<string, Entry> {
  declare readonly owner: Dir;
  #order?: DirOrder;
  orderedAfter(after?: string): IterableIterator<string> {
    // One build per ordinary directory, not per open, page, rewind, or EOF.
    // After it exists, membership changes maintain order in logarithmic work.
    return (this.#order ??= new DirOrder([...this.keys()])).after(after);
  }
  constructor(owner: Dir) { super(); this.owner = owner; }
  override set(name: string, e: Entry): this {
    counted.changes++;
    const was = super.get(name);
    if (was !== e) {
      if (was instanceof Dir) this.#out(was, name);
      if (e instanceof Dir) { e.parent = this.owner; e.name = name; e.lies = true; counted.placed++; }
      // A file knows a folder it was put in: by it, the tree that holds its bytes once they are read (File.loaded).
      else if (e instanceof File) e.home = this.owner;
    }
    if (was === undefined) this.#order?.insert(name);
    return super.set(name, e);
  }
  override delete(name: string): boolean {
    const was = super.get(name), had = super.delete(name);
    if (had) { counted.changes++; this.#order?.remove(name); if (was instanceof Dir) this.#out(was, name); }
    return had;
  }
  override clear(): void {
    if (this.size) counted.changes++;
    for (const [name, e] of super.entries()) if (e instanceof Dir) this.#out(e, name);
    super.clear();
    this.#order?.clear();
  }
  /** Expose the existing authenticated base without recording a guest write. */
  protected reveal(name: string, entry: Entry): Entry {
    if (entry instanceof Dir) { entry.parent = this.owner; entry.name = name; entry.lies = true; }
    else if (entry instanceof File) entry.home = this.owner;
    super.set(name, entry);
    return entry;
  }
  /** `dir` is no longer here as `name`: it lies nowhere, unless it was put elsewhere first (a rename puts before it takes out). */
  #out(dir: Dir, name: string): void {
    if (dir.parent === this.owner && dir.name === name) { dir.lies = false; counted.placed++; }
  }
}

/** Internal observers withdraw executable mappings synchronously at the mutation. */
class ExecutableChanges {
  revision = 0;
  #observers?: Set<() => void>;

  watch(withdraw: () => void): () => void {
    const observers = this.#observers ??= new Set();
    observers.add(withdraw);
    return () => { observers.delete(withdraw); };
  }

  changed(): void {
    this.revision++;
    const observers = this.#observers;
    this.#observers = undefined;
    if (observers) for (const withdraw of observers) withdraw();
  }
}

export class Node {
  #mode: number;
  #executable?: ExecutableChanges;
  declare ino: number;
  declare uid: number;
  declare gid: number;
  declare nlink: number;
  declare mtime: number;
  /** Times set (utimensat keeps nanoseconds): access, and the changes of its contents and of what it is. */
  declare atime?: number;
  declare atimeNs?: number;
  declare mtimeNs?: number;
  declare ctime?: number;
  /** Its extended attributes (sys-file.ts), as tmpfs keeps them. */
  declare xattrs?: Map<string, Uint8Array> | null;
  /** The mounts that cover it, in whatever mount each is (null, or not there: none). */
  declare covered?: Mount[] | null;
  constructor(mode: number) {
    this.#mode = mode;
    this.ino = inodes++;
    this.uid = 0;
    this.gid = 0;
    this.nlink = 1;
    this.mtime = epoch();
  }
  get mode(): number { return this.#mode; }
  set mode(mode: number) {
    const previous = this.#mode;
    this.#mode = mode;
    if ((previous ^ mode) & (S_IFMT | 0o6000)) this.executableChanged();
  }
  get execRevision(): number { return (this.#executable ??= new ExecutableChanges()).revision; }
  watchExecutable(withdraw: () => void): () => void {
    return (this.#executable ??= new ExecutableChanges()).watch(withdraw);
  }
  protected executableChanged(): void { this.#executable?.changed(); }
  get type() { return this.mode & S_IFMT; }
  get isDir() { return this.type === S_IFDIR; }
  get isFile() { return this.type === S_IFREG; }
  get isLink() { return this.type === S_IFLNK; }
}

/**
 * A MAP_SHARED mapping of a file (File.map): bytes [off, off + length) of it at `start` in `proc`'s memory, and what it
 * last had in common with the file (`seen`).
 */
export interface Mapping {
  proc: {readonly bytes: Uint8Array; sharedMappingsChanged?(): void};
  start: number;
  length: number;
  off: number;
  seen?: Uint8Array;
  /** Optional set of dirty page starts in file coordinates. */
  pending?: {pages: ReadonlySet<number>; settled(page: number): void};
  resized?(size: number): void;
}

/** A read-only alias of file bytes. The VM consumes each publication in
 * place during the same turn. Bytes between the supplied data and `end`
 * have been cleared by a size change. The data view must not escape. */
export interface FileReadMapping {
  readonly offset: number;
  readonly length: number;
  publish(start: number, end: number, data: Uint8Array, size: number): void;
}

/**
 * The most a file holds here: its bytes are one array, with no holes kept, and 2 GiB less a byte is what every engine
 * this runs on gives one array. A length past it is EFBIG (Linux's tmpfs keeps the holes, and takes any length).
 */
export const FILE_MOST = 2 ** 31 - 1;

export class File extends Node {
  #size: number;
  #version = 0;
  #origin?: string;
  // A writable shared mapping can change the source independently of file writes.
  #maps: Set<Mapping> | null = null;
  #loading = false;
  #loadConflict = false;
  #ownedLoader?: () => Uint8Array;
  #ownsLoadedBytes = false;
  #readMappings?: Set<FileReadMapping>;
  /** A synchronous source cannot wait for its own stack. Poison even a swallowed reentry. */
  #notLoading(): void {
    if (!this.#loading) return;
    this.#loadConflict = true;
    throw new FsError(E.IO);
  }
  declare _data: Uint8Array;
  declare load: (() => Uint8Array) | null;
  declare reload: (() => Uint8Array) | null;
  declare shared: boolean;
  /** The folder it was last put in (Entries), and the files its tree holds read (Loaded.files) while it is one of them. */
  declare home: Dir | null;
  declare pool: Set<File> | null;
  constructor(data: Uint8Array = new Uint8Array(0), mode = 0o644, load: (() => Uint8Array) | null = null,
      ownership?: 'owned') {
    super(S_IFREG | mode);
    this._data = data;
    this.#size = data.length;
    this.load = load; // () => Uint8Array, called once on first access
    this.reload = load; // the same, kept: unchanged bytes can be let go and read again
    if (ownership === 'owned' && load) this.#ownedLoader = load;
    this.shared = false; // a view of the bytes was handed out (share): change a copy
    this.home = null;
    this.pool = null;
  }
  get size(): number { return this.#size; }
  set size(size: number) {
    if (size === this.#size) return;
    this.#size = size;
    this.executableChanged();
  }
  /** Content revision, independent of the file's timestamps. */
  get version(): number { return this.#version; }
  set version(version: number) {
    if (version === this.#version) return;
    this.#version = version;
    this.executableChanged();
  }
  /** The pack entry supplying the original bytes and any kept translation. */
  get origin(): string | undefined { return this.#origin; }
  set origin(origin: string | undefined) {
    if (origin === this.#origin) return;
    this.#origin = origin;
    this.executableChanged();
  }
  get maps(): ReadonlySet<Mapping> | null { return this.#maps; }
  /** The original loader transferred this backing to a plain inode. */
  static ownsLoadedBacking(file: File, bytes: Uint8Array): boolean {
    return Object.getPrototypeOf(file) === File.prototype && file.#ownsLoadedBytes && bytes.buffer === file._data.buffer;
  }

  /** A check used when static preparation must avoid a user-defined revision getter. */
  static plainVersion(file: File, revision: number): boolean {
    const own = Object.getOwnPropertyDescriptor(file, 'version');
    if (own) return own.value === revision;
    return Object.getPrototypeOf(file) === File.prototype &&
      Object.getOwnPropertyDescriptor(File.prototype, 'version')?.get === fileVersion &&
      file.#version === revision;
  }
  /**
   * Its bytes came from its loader, which can give them again: the tree it lies in holds them, found from the folder
   * it was last put in up to the tree's root (one in no tree is held by none: it is not counted, and not let go).
   */
  #loaded(): void {
    if (!this.reload) return;
    this.holdLoaded();
  }
  protected holdLoaded(): void {
    let dir = this.home ?? undefined;
    while (dir && !dir.loaded) dir = dir.parent;
    this.pool = dir?.loaded?.files ?? null;
    this.pool?.add(this);
  }
  /** Its bytes are its own now, or gone back to its loader: its tree holds them no longer. */
  protected unholdLoaded(): void { this.pool?.delete(this); this.pool = null; }
  /** Resident payload bytes, not a mutable data view or total allocator memory. */
  heldBytes(): number { return this._data.length; }
  releasableBytes(): number { return this.heldBytes(); }
  get data(): Uint8Array {
    this.#notLoading();
    if (this.load) {
      // Its bytes not to be had (its pack gave other bytes than its table names, or nothing): the call that wanted
      // them fails as a read of a disk's bad block does (EIO), said once here, and a later call asks again.
      this.#loading = true;
      this.#loadConflict = false;
      try {
        const loader = this.load, bytes = loader();
        if (this.#loadConflict) throw new FsError(E.IO);
        this._data = bytes;
        this.#ownsLoadedBytes = loader === this.#ownedLoader;
      } catch (e) { console.warn(e instanceof Error ? e.message : String(e)); throw new FsError(E.IO); }
      finally { this.#loading = false; this.#loadConflict = false; }
      this.size = this._data.length;
      this.load = null;
      this.#loaded();
    }
    return this._data;
  }
  /** Resolve a lazy source before selecting positions or changing ownership. */
  materialize(): void { this.#notLoading(); if (this.load) void this.data; }
  /** Bytes [start, end) — a view, not a copy. */
  read(start: number, end: number): Uint8Array {
    if (this.maps) this.settle(start, end);
    return this.range(start, end);
  }
  /** A retained range, independent of subsequent file or mapping changes. */
  snapshotRange(start: number, end: number): Uint8Array { return new Uint8Array(this.read(start, end)); }
  /** Internal payload access. Mapping visibility remains owned by this inode. */
  protected range(start: number, end: number): Uint8Array { return this.data.subarray(start, Math.min(end, this.size)); }
  protected replaceRange(at: number, bytes: Uint8Array): void { this.data.set(bytes, at); }
  /** Copy a range into a caller-owned destination, returning the bytes copied.
   * No file view escapes. The destination must fit the actual bytes read; a
   * failed copy does not report success to a syscall or advance its offset.
   * This separates consuming reads from legacy mutable read/data views and
   * retained share/bytes snapshots; it does not change those APIs' semantics.
   */
  readInto(start: number, into: Uint8Array, at: number, length: number, ready?: () => void): number {
    let bytes: Uint8Array;
    try { bytes = this.read(start, start + length); }
    catch (error) { ready?.(); throw error; }
    ready?.();
    Uint8Array.prototype.set.call(into, bytes, at);
    return bytes.length;
  }
  /** The exact contents as a view, not a copy: a later write changes a copy, never what was handed out. */
  share(): Uint8Array {
    if (this.maps) this.settle();
    const data = this.data;
    this.shared = true;
    return data.subarray(0, this.size);
  }
  /**
   * Its bytes, given (a hot program's, sent with its translation, checked against the root's digest of it): the very
   * bytes its loader would read, so they are not read.
   */
  given(bytes: Uint8Array): void {
    this.#notLoading();
    if (!this.load) return;
    this._data = bytes;
    this.#ownsLoadedBytes = false;
    this.size = bytes.length;
    this.load = null;
    this.#loaded();
  }
  /** About to change the bytes: from here on they are this file's own. */
  own(): void {
    this.#notLoading();
    if (this.shared) { this._data = new Uint8Array(this.data.subarray(0, this.size)); this.shared = false; }
    this.unholdLoaded();
    this.reload = null;
    this.#ownedLoader = undefined;
    this.#ownsLoadedBytes = false;
  }
  /** Let go of bytes its loader can give again (unchanged since); returns how many. */
  release(): number {
    this.#notLoading();
    if (this.load || !this.reload || this.version !== 0) return 0;
    const n = this._data.length;
    this._data = new Uint8Array(0);
    this.#ownsLoadedBytes = false;
    this.shared = false;
    this.load = this.reload;
    this.unholdLoaded();
    return n;
  }
  /** A syscall may lend one stable guest span to write(), without a payload snapshot.
   * No loader can call out before the copy, and no existing view shares the backing.
   * Shared/resizable buffers and other File implementations need their own transfer rules.
   */
  canBorrowWriteBytes(source: Uint8Array): boolean {
    if (Object.getPrototypeOf(this) !== File.prototype || this.#loading ||
        this.load || this.reload || this.pool || this.shared || this.#maps || this.#readMappings)
      return false;
    const from = source.buffer, into = this._data.buffer;
    return from instanceof ArrayBuffer && !from.resizable && into instanceof ArrayBuffer &&
      !into.resizable && from !== into && Object.getPrototypeOf(this._data) === Uint8Array.prototype;
  }

  write(at: number, bytes: Uint8Array): number {
    this.materialize();
    this.own();
    const was = this.size;
    const need = at + bytes.length;
    let data = this.data;
    if (need > data.length) {
      const grown = new Uint8Array(Math.max(need, data.length * 2, 64));
      grown.set(data.subarray(0, this.size));
      data = this._data = grown;
    }
    data.set(bytes, at);
    this.size = Math.max(this.size, need);
    this.mtime = epoch();
    this.version++;
    counted.changes++;
    // A write beyond EOF also makes the zero-filled gap visible.
    if (this.#readMappings) this.#publishReads(Math.min(was, at), need);
    if (this.maps) this.show(Math.min(was, at), need, null, this.size !== was);
    return bytes.length;
  }
  /**
   * Its length made `length`: cut there, or grown to it with zeros. A whole number from 0 to FILE_MOST: one that is not
   * is refused here whoever asks (EINVAL, EFBIG), and one there is no room for is ENOSPC; refused, nothing of the file
   * is changed. (Before: any number became its size, a negative one too.)
   */
  truncate(length: number): void {
    if (!Number.isInteger(length) || length < 0) fail(E.INVAL);
    if (length > FILE_MOST) fail(E.FBIG);
    this.materialize();
    this.checkResize(length);
    if (this.maps) this.settle();
    const was = this.size;
    // A retained view cannot back the new inode. Copy the arbitrary live
    // prefix once into its final zero-tailed array, not through an exact-size
    // COW array first. Spare capacity in the retained backing is not file data.
    const detachOnGrowth = this.shared && length > was;
    if (!detachOnGrowth) this.own();
    const data = this.data;
    if (detachOnGrowth || length > data.length) {
      let grown: Uint8Array;
      try { grown = new Uint8Array(length); } catch {
        // Keep the old refusal boundary: ownership is resolved before
        // ENOSPC, and a failure resolving ownership is not masked by it.
        if (detachOnGrowth) this.own();
        return fail(E.NOSPC);
      }
      grown.set(data.subarray(0, was));
      this._data = grown;
      if (detachOnGrowth) { this.shared = false; this.own(); }
    } else {
      data.fill(0, length, was);
    }
    this.size = length;
    this.mtime = epoch();
    this.version++;
    counted.changes++;
    const start = Math.min(was, length), end = Math.max(was, length);
    if (this.#readMappings) this.#publishReads(start, end);
    if (this.maps) this.show(start, end, null, length !== was);
  }
  protected checkResize(_length: number): void {}
  /** The exact contents as an independent array. */
  bytes(): Uint8Array {
    if (this.maps) this.settle();
    return this.data.slice(0, this.size);
  }

  /** Whether writable mappings have another view to publish their changes to. */
  get hasSharedAliases(): boolean { return !!this.#readMappings || (this.maps?.size ?? 0) > 1; }

  refreshSharedAliases(): void {
    if (this.maps) for (const {proc} of this.maps) proc.sharedMappingsChanged?.();
  }

  mapReadOnly(mapping: FileReadMapping): void {
    const first = !this.#readMappings;
    (this.#readMappings ??= new Set()).add(mapping);
    if (first) this.refreshSharedAliases();
  }

  unmapReadOnly(mapping: FileReadMapping): void {
    if (this.#readMappings?.delete(mapping) && !this.#readMappings.size) {
      this.#readMappings = undefined;
      this.refreshSharedAliases();
    }
  }

  #publishReads(start: number, end: number, bytes?: Uint8Array): void {
    for (const m of this.#readMappings!) {
      const a = Math.max(start, m.offset), b = Math.min(end, m.offset + m.length);
      if (a >= b) continue;
      const part = bytes ? bytes.subarray(a - start, b - start) : this.range(a, Math.min(b, this.size));
      m.publish(a, b, part, this.size);
    }
  }

  /**
   * A MAP_SHARED mapping of it begins: {proc, start, length, off}, bytes [off, off + length) of it at `start` in that
   * process's memory, which holds them already. Each mapping keeps what it last had in common with the file (`seen`),
   * so what changed in its memory since is told from what changed elsewhere: only that goes to the file, and from
   * the file to every other mapping (another process's memory: fork, or the same file mapped twice).
   */
  map(m: Mapping): void {
    this.#notLoading();
    const bytes = m.proc.bytes.subarray(m.start, m.start + m.length);
    // Reuse the first live mapping's baseline when its extent and initial bytes agree.
    // Looking at one candidate keeps registration bounded even for many extents. A mapping can
    // begin after an exposed file view changed; that requires its own baseline. Do not
    // share subranges: a small surviving mapping must not retain a larger snapshot.
    const other = this.maps?.values().next().value;
    m.seen = other && other.off === m.off && other.length === m.length
      && sameBytes(other.seen!, bytes) ? other.seen : bytes.slice();
    if (this.#maps) this.#maps.add(m);
    else {
      this.#maps = new Set([m]);
      counted.mapped++;
      this.executableChanged();
    }
  }
  /** It ends: what was written through it stays. */
  unmap(m: Mapping): void {
    if (!this.maps) return;
    this.settle(m.off, m.off + m.length, m);
    this.abandon(m);
  }
  /** An invalidated execution owner cannot supply trustworthy mapping bytes.
   * Remove only the observation record: never read guest memory or write back.
   * Unobserved writes are not recovered by this abnormal retirement path.
   */
  abandon(m: Mapping): void {
    if (!this.#maps?.delete(m)) return;
    if (!this.#maps.size) { this.#maps = null; counted.mapped--; }
  }
  /** What was written through the mappings (all, or `only`) into [start, end) goes to the bytes and the other mappings. */
  settle(start = 0, end = this.size, only: Mapping | null = null): void {
    this.#notLoading();
    for (const m of only ? [only] : [...this.maps ?? []]) {
      const a = Math.max(start, m.off), b = Math.min(end, m.off + m.length, this.size);
      if (a >= b || m.pending?.pages.size === 0) continue;
      const memory = m.proc.bytes;
      if (m.pending) {
        // Finish an intersecting tracked page in full before rearming its writes.
        for (const page of m.pending.pages) {
          if (page >= b || page + PAGE <= a) continue;
          this.#settlePage(m, memory, page, Math.min(page + PAGE, m.off + m.length, this.size));
          m.pending.settled(page);
        }
        continue;
      }
      for (let page = a; page < b; page = (Math.floor(page / PAGE) + 1) * PAGE) {
        this.#settlePage(m, memory, page, Math.min(b, (Math.floor(page / PAGE) + 1) * PAGE));
      }
    }
  }

  #settlePage(m: Mapping, memory: Uint8Array, page: number, end: number): void {
    const base = m.start - m.off, seen = m.seen!;
    if (sameBytes(memory.subarray(base + page, base + end), seen.subarray(page - m.off, end - m.off))) return;
    // Invalidate the previous revision before the first run can change bytes.
    this.version++;
    counted.changes++;
    this.mtime = epoch();
    for (let at = page; at < end;) {
      if (memory[base + at] === seen[at - m.off]) { at++; continue; }
      let after = at + 1;
      while (after < end && memory[base + after] !== seen[after - m.off]) after++;
      this.publishRange(at, memory.slice(base + at, base + after));
      at = after;
    }
  }
  /** Keep each accepted run's ownership, canonical update and publication ordered.
   * Specialized storage may reduce boundary work, not batch later observations. */
  protected publishRange(at: number, bytes: Uint8Array): void {
    this.own();
    this.replaceRange(at, bytes);
    if (this.#readMappings) this.#publishReads(at, at + bytes.length, bytes);
    this.show(at, at + bytes.length, bytes);
  }
  /** Bytes [start, end) are these now (`bytes`, or the file's own; zero past its end, as a new page is) in every mapping. */
  protected show(start: number, end: number, bytes: Uint8Array | null = null, resized = false): void {
    for (const m of this.maps ?? []) {
      const a = Math.max(start, m.off), b = Math.min(end, m.off + m.length);
      if (a >= b) continue;
      const part = bytes ? bytes.subarray(a - start, b - start) : this.range(a, Math.max(a, Math.min(b, this.size)));
      for (const [into, at] of [[m.proc.bytes, m.start + a - m.off], [m.seen!, a - m.off]] as const) {
        into.set(part, at);
        into.fill(0, at + part.length, at + b - a);
      }
      if (resized) m.resized?.(this.size);
    }
  }
}

const fileVersion = Object.getOwnPropertyDescriptor(File.prototype, 'version')!.get;

const SEAL = {SEAL: 1, SHRINK: 2, GROW: 4};
/** Anonymous memfd storage: size seals belong to the file, not any one descriptor or mapping. */
export class Memfd extends File {
  #seals: number;

  constructor(allowSealing: boolean) {
    super(new Uint8Array(0), 0o777);
    this.#seals = allowSealing ? 0 : SEAL.SEAL;
  }

  get seals(): number { return this.#seals; }

  addSeals(seals: number): void {
    // The write/execute seals need mapping protections this runtime does not enforce.
    if (seals & ~(SEAL.SEAL | SEAL.SHRINK | SEAL.GROW)) fail(E.INVAL);
    if (this.#seals & SEAL.SEAL) fail(E.PERM);
    this.#seals |= seals;
  }

  /** GROW also forbids fallocate past EOF with KEEP_SIZE, but not punching an existing hole. */
  checkGrowth(end: number): void {
    if (end > this.size && this.#seals & SEAL.GROW) fail(E.PERM);
  }

  protected override checkResize(length: number): void {
    if (length < this.size && this.#seals & SEAL.SHRINK) fail(E.PERM);
    this.checkGrowth(length);
  }

  override write(at: number, bytes: Uint8Array): number {
    if (!bytes.length) return 0;
    if (at + bytes.length > this.size && this.#seals & SEAL.GROW) {
      // Linux shmem writes page by page: earlier whole pages can be accepted
      // before the write that would extend the file is refused.
      const room = Math.floor(this.size / PAGE) * PAGE - at;
      if (room <= 0) fail(E.PERM);
      bytes = bytes.subarray(0, room);
    }
    return super.write(at, bytes);
  }
}

const PAGE = 4096;

/** Compare aligned byte extents a word at a time. */
export function sameBytes(x: Uint8Array, y: Uint8Array): boolean {
  if (x.length !== y.length) return false;
  let k = 0;
  if (x.byteOffset % 4 === 0 && y.byteOffset % 4 === 0) {
    const n = Math.floor(x.length / 4), u = new Uint32Array(x.buffer, x.byteOffset, n), v = new Uint32Array(y.buffer, y.byteOffset, n);
    for (; k < n; k++) if (u[k] !== v[k]) return false;
    k = n * 4;
  }
  for (; k < x.length; k++) if (x[k] !== y[k]) return false;
  return true;
}

export class Dir extends Node {
  readonly #entries = new Entries(this);
  /**
   * Where it lies, as the directory it is in keeps it (Entries): that directory, its name there, and whether it still
   * lies there (false once taken out or written over: where it lay is kept, for ".." and for what /proc says of it).
   * `lies` undefined: no directory keeps it (the root, and one made as it is looked at: /proc's).
   */
  declare parent?: Dir;
  declare name?: string;
  declare lies?: boolean;
  /** A tree's root alone: what the tree holds of its files' bytes (Vfs.loaded). */
  declare loaded?: Loaded;
  constructor(mode = 0o755) {
    super(S_IFDIR | mode);
    this.nlink = 2;
  }
  /** What is in it, by name (procfs.ts's are made as they are looked at). */
  get entries(): Map<string, Entry> { return this.#entries; }
  namesAfter(after?: string): IterableIterator<string> {
    const entries = this.entries;
    if (entries === this.#entries) return this.#entries.orderedAfter(after);
    // A virtual directory computes live names for each observation and does
    // not yet have the ordinary Entries membership notifications.
    const names = [...entries.keys()].sort();
    let lo = 0;
    if (after !== undefined) for (let hi = names.length; lo < hi;) {
      const mid = (lo + hi) >> 1;
      if (names[mid] <= after) lo = mid + 1;
      else hi = mid;
    }
    return (function* () { for (let i = lo; i < names.length; i++) yield names[i]; })();
  }
}

export class Link extends Node {
  readonly #target: string;
  constructor(target: string) {
    super(S_IFLNK | 0o777);
    this.#target = target;
  }
  /** Where it points (procfs.ts's are made as they are followed). */
  get target(): string { return this.#target; }
  /**
   * One that leads to what something holds, not along a path (/proc's links to a descriptor, to where a process
   * works, to a namespace): where a walk through it goes on, a place, or what holds no node (`held`); or the errno.
   */
  declare leap?: () => {mnt?: Mount; node?: Entry; held?: unknown} | number;
  get size(): number { return new TextEncoder().encode(this.target).length; }
}

/** A named pipe (mkfifo): what its opens share is one pipe, made afresh once every end of the last is closed. */
export class Fifo extends Node {
  declare pipe: Pipe | null;
  readonly size = 0;
  constructor(mode = 0o644) { super(S_IFIFO | mode); this.pipe = null; }
}

/** A local socket's name (bind on a path): what connect finds there is the socket bound to it, while it is open. */
export class SocketName extends Node {
  declare endpoint: BoundSocket | null;
  readonly size = 0;
  constructor(mode = 0o755) { super(S_IFSOCK | mode); this.endpoint = null; }
}

export class Device extends Node {
  declare readonly rdev: number;
  declare readonly readDevice: (n: number) => Uint8Array;
  declare readonly writeDevice: (bytes: Uint8Array) => number;
  /** No driver is behind its number here: opened, there is no such device (ENXIO). */
  declare readonly none?: boolean;
  readonly size = 0;
  constructor(rdev: number, read: (n: number) => Uint8Array, write: (bytes: Uint8Array) => number, type = S_IFCHR) {
    super(type | 0o666);
    this.rdev = rdev;
    this.readDevice = read;
    this.writeDevice = write;
  }
}

const nothing = (): Uint8Array => new Uint8Array(0), taken = (b: Uint8Array): number => b.length;
/** What stands behind a character device's number (major << 8 | minor), where something does. */
const DRIVERS: Record<number, [(n: number) => Uint8Array, (b: Uint8Array) => number]> = {
  0x103: [nothing, taken], // null
  0x105: [(n) => new Uint8Array(n), taken], // zero
  0x107: [(n) => new Uint8Array(n), () => fail(E.NOSPC)], // full
  0x108: [(n) => random(Math.min(n, 65536)), taken], // random
  0x109: [(n) => random(Math.min(n, 65536)), taken], // urandom
  0x500: [nothing, taken], // tty: the controlling terminal (sys-file.ts opens it as such)
  0x502: [nothing, taken], // ptmx: a new terminal of the devpts beside it (sys-file.ts opens it as such)
};
/** A device node for number `rdev` (mknod's): a character device, or (`block`) a block device, which none here stands behind. */
export function device(rdev: number, mode: number, block = false): Device {
  const driver = block ? undefined : DRIVERS[rdev];
  const d = new Device(rdev, driver?.[0] ?? (() => fail(E.NXIO)), driver?.[1] ?? (() => fail(E.NXIO)), block ? S_IFBLK : S_IFCHR);
  d.mode = (d.mode & S_IFMT) | (mode & 0o7777);
  if (!driver) (d as {none?: boolean}).none = true;
  return d;
}

/** Any node of the tree. */
export type Entry = File | Dir | Link | Fifo | SocketName | Device;

export const E = {PERM: 1, NOENT: 2, IO: 5, BADF: 9, CHILD: 10, AGAIN: 11, NOMEM: 12, ACCES: 13, FAULT: 14, EXIST: 17,
  XDEV: 18, NOTDIR: 20, ISDIR: 21, INVAL: 22, MFILE: 24, NOTTY: 25, FBIG: 27, NOSPC: 28, SPIPE: 29, RANGE: 34, NOSYS: 38,
  NOTEMPTY: 39, LOOP: 40, NAMETOOLONG: 36, PIPE: 32, NOEXEC: 8, SRCH: 3, INTR: 4, AFNOSUPPORT: 97, NXIO: 6, TIMEDOUT: 110,
  OPNOTSUPP: 95, BUSY: 16, NODEV: 19, NODATA: 61, LIBBAD: 80, TOOBIG: 7, ROFS: 30, MLINK: 31, USERS: 87, NOTBLK: 15};

/**
 * A call's failure, as the errno it answers (thrown where it cannot go on; the call's value, Kernel.attempt). Not an
 * Error: it is what a call says, not a fault, and the stack an Error takes cost more than the call (2.6 µs a failure,
 * where a shell's PATH search and a compiler's include path fail by the hundred).
 */
export class FsError {
  declare readonly errno: number;
  constructor(errno: number) { this.errno = errno; }
  get message(): string { return `errno ${this.errno}`; }
  toString(): string { return `FsError: ${this.message}`; }
}

const fail = (errno: number): never => { throw new FsError(errno); };

// ---- What is mounted. A file system is a tree with what it is (`Super`: its kind, where it came from, how it was
// asked for); a mount is one look at such a tree, or a part of one, from a place in another mount (`Mount`), with
// what that look allows (read-only, no devices, no programs run from it). A place is a mount and a node in it
// (`Place`): a process's root, where it works, what a descriptor holds. One tree is reached by as many mounts as
// there are (a bind is a second mount of the same nodes), and a namespace is the mounts under its root. What makes
// and moves them is mount.ts; here is what a path is walked by.

/** A mount's flags, as mount_setattr(2) numbers them (the three times of access are one field, ATIME). */
export const MNT = {RDONLY: 1, NOSUID: 2, NODEV: 4, NOEXEC: 8, ATIME: 0x70, NOATIME: 0x10, STRICTATIME: 0x20, NODIRATIME: 0x80, NOSYMFOLLOW: 0x200000};

let supers = 0;
/** A file system: one tree, however often it is mounted. */
export class Super {
  /** Its device number (st_dev; mountinfo's major:minor): no disk's, so major 0. */
  readonly dev = ((n: number): number => (n & 0xff) | ((n & ~0xff) << 12))(++supers + 19);
  /** Read-only as a whole (every mount of it), and what else was asked of it, as mountinfo says after rw or ro. */
  readonly = false;
  options = '';
  /** No device node in it is a device (one mounted by a user namespace that is not the first: a device is the machine's). */
  nodev = false;
  /** Whose it is: the user namespace it was mounted in (cred.ts), and what its kind keeps of it (a devpts's terminals, a proc's processes). */
  owner: object | null = null;
  data: unknown = null;
  declare readonly kind: string;
  declare readonly magic: number;
  declare source: string;
  declare readonly root: Entry;
  constructor(kind: string, magic: number, root: Entry, source = kind) { this.kind = kind; this.magic = magic; this.root = root; this.source = source; }
}

let mounts = 0;
export class Mount {
  readonly id = ++mounts + 20;
  /** The mount it is in and the node there it covers; that node's directory and name there (a file's has no other way up). */
  #parent: Mount | null = null;
  #point: Entry | null = null;
  #space: object | null = null;
  #executable = new ExecutableChanges();
  get parent(): Mount | null { return this.#parent; }
  set parent(parent: Mount | null) {
    if (parent === this.#parent) return;
    this.#parent = parent;
    this.#executable.changed();
  }
  get point(): Entry | null { return this.#point; }
  set point(point: Entry | null) {
    if (point === this.#point) return;
    this.#point = point;
    this.#executable.changed();
  }
  pointDir: Dir | null = null;
  pointName = '';
  /** Where its root lies in its file system, where that root is no directory (a file bound): its directory and name. */
  rootDir: Dir | null = null;
  rootName = '';
  readonly children = new Set<Mount>();
  #flags = 0;
  get flags(): number { return this.#flags; }
  set flags(flags: number) {
    const changed = (flags ^ this.#flags) & MNT.NOEXEC;
    this.#flags = flags;
    if (changed) this.#executable.changed();
  }
  /** Removing and restoring a mount or its execution permission retires old grants. */
  get execRevision(): number { return this.#executable.revision; }
  watchExecutable(withdraw: () => void): () => void {
    return this.#executable.watch(withdraw);
  }
  /** How what is mounted under it spreads: to its peers (`group`), from its master (`master`), or neither; `unbindable`: nor copied. */
  group = 0;
  master = 0;
  unbindable = false;
  /** The namespace it is in (mount.ts Space); null once taken out, or not yet put in (open_tree's copy). */
  get space(): object | null { return this.#space; }
  set space(space: object | null) {
    if (space === this.#space) return;
    this.#space = space;
    this.#executable.changed();
  }
  /** What holds it: descriptors, where processes work and their roots (a mount held is busy to umount). */
  refs = 0;
  /** It, and the flags it has, came with a namespace from a more privileged one: not taken away, nor loosened (mount.ts). */
  locked = false;
  lockedFlags = 0;
  declare readonly sb: Super;
  declare readonly root: Entry;
  constructor(sb: Super, root: Entry = sb.root, flags = 0) { this.sb = sb; this.root = root; this.flags = flags; }
}

/** A mount and a node in it. */
export interface Place { mnt: Mount; node: Entry }
/**
 * Where a walk came to: its node (null when only its last name is missing: what a creation wants) in `mnt`, and the
 * directory and name it was found by, in `up` (the mount of that directory: another, where the node is what is
 * mounted there). `held`: it was reached through what something holds open (/proc's fd links), which may have no
 * node at all (a pipe, a socket).
 */
export interface Found { mnt: Mount; node: Entry | null; parent: Dir; name: string; up: Mount; held?: unknown }
/** Who walks: its root, and who it is (cred.ts: null, one that is asked nothing). */
export interface Walker { root: Place; cred: object | null }
/** Whether one who is `cred` may look a name up in `dir` (cred.ts sets it: here nothing is known of users). */
export const guard: {search: ((cred: object, dir: Dir) => boolean) | null} = {search: null};

/** How a path is walked: its last link followed; openat2's rules (RESOLVE_*); `DOWN`: what is mounted on what it comes to is entered (umount's). */
export const WALK = {NO_XDEV: 1, NO_MAGICLINKS: 2, NO_SYMLINKS: 4, BENEATH: 8, IN_ROOT: 16, FOLLOW: 0x100, DOWN: 0x200};

const SLASH = 47, DOT = 46;
/**
 * How a path ends: `slash`, with a slash after its last name (what it names must be a folder); `dot`, with "." (1)
 * or ".." (2) as that name, which names no entry to take away or to move; `bare`, the path without the slashes at
 * its end. A call that changes a folder's entries (unlink, rmdir, rename) asks, since the walk goes through both.
 */
export function ending(path: string): {slash: boolean; dot: 0 | 1 | 2; bare: string} {
  let n = path.length;
  while (n > 1 && path.charCodeAt(n - 1) === SLASH) n--;
  const bare = path.slice(0, n), last = bare.slice(bare.lastIndexOf('/') + 1);
  return {slash: n < path.length, dot: last === '.' ? 1 : last === '..' ? 2 : 0, bare};
}

/** Whether `path` from `at` on holds no component but empty ones and "." (the one before `at` is its last). */
function onlyDots(path: string, at: number): boolean {
  for (let i = at; i < path.length; i++) {
    const c = path.charCodeAt(i);
    if (c === SLASH) continue;
    if (c === DOT && (i + 1 === path.length || path.charCodeAt(i + 1) === SLASH)) continue;
    return false;
  }
  return true;
}

/** What is mounted on `node` of `mnt`, and on that, to the last: where a walk that comes to `node` is. */
export function down(mnt: Mount, node: Entry): Place {
  for (let over = node.covered; over; over = node.covered) {
    let top: Mount | undefined;
    for (const m of over) if (m.parent === mnt) top = m;
    if (!top) break;
    mnt = top;
    node = top.root;
  }
  return {mnt, node};
}

/**
 * `path` walked from `from` by `who`, a name at a time, in place (no array of its names made: a stat or an open of
 * a short path would spend most of its time there). A link is followed from the directory it is in; ".." is the
 * directory a directory lies in, the one a mount covers where it is a mount's root, and nothing above who's root;
 * a name that something is mounted on is what is mounted there. The errno where it fails, given back, not thrown:
 * a name that is not there is most of what a shell's PATH search and a compiler's include path ask.
 *
 * `how` (WALK): FOLLOW its last link; BENEATH: it leads nowhere out of where it starts (a path or a link from the
 * root, ".." past the start: EXDEV); IN_ROOT: where it starts is its root; NO_SYMLINKS, NO_MAGICLINKS: no link is
 * followed (ELOOP), none that leads to what something holds; NO_XDEV: it stays in the mount it starts in.
 */
export function walk(who: Walker, path: string, from: Place, how = WALK.FOLLOW, scope: Place | null = how & (WALK.BENEATH | WALK.IN_ROOT) ? from : null, depth = 0): Found | number {
  if (depth > 40) return E.LOOP;
  if (path === '') return E.NOENT;
  const n = path.length, root = scope ?? who.root, cred = who.cred, search = cred ? guard.search : null;
  let mnt: Mount, node: Entry;
  if (path.charCodeAt(0) === SLASH) {
    if (how & WALK.BENEATH) return E.XDEV;
    if (how & WALK.NO_XDEV && from.mnt !== root.mnt) return E.XDEV;
    ({mnt, node} = root);
  } else ({mnt, node} = from);
  let parent: Dir | null = null, name = '', up = mnt, held: unknown;
  for (let i = 0; i < n;) {
    if (path.charCodeAt(i) === SLASH) { i++; continue; }
    const start = i;
    let end = path.indexOf('/', i);
    if (end < 0) end = n;
    i = end;
    if (end - start === 1 && path.charCodeAt(start) === DOT) continue;
    // (".." is asked of a folder as any name is: through a file it is ENOTDIR, not the folder the file lies in.)
    if (!(node instanceof Dir)) return E.NOTDIR;
    if (search && !search(cred!, node)) return E.ACCES;
    held = undefined;
    if (end - start === 2 && path.charCodeAt(start) === DOT && path.charCodeAt(start + 1) === DOT) {
      if (mnt === root.mnt && node === root.node) { if (how & WALK.BENEATH) return E.XDEV; continue; }
      // Out of a mount's root: the directory the mount covers lies in (and so on up, where that is a root too).
      let m = mnt, d: Entry = node, top = false;
      while (d === m.root) {
        if (!m.parent || !m.point) { top = true; break; }
        d = m.point;
        m = m.parent;
        if (m === root.mnt && d === root.node) { top = true; break; }
      }
      if (top) continue;
      if (m !== mnt && how & WALK.NO_XDEV) return E.XDEV;
      const above = d instanceof Dir ? d.parent : m.pointDir;
      if (!above) continue;
      ({mnt, node} = down(m, above));
      if (mnt !== m && how & WALK.NO_XDEV) return E.XDEV;
      parent = null;
      continue;
    }
    const part = path.slice(start, end), child = node.entries.get(part);
    // Its last name with more of the path after it (a slash, "." or ".."): the path goes through what it names,
    // which must then be a folder (ENOTDIR for a file, as Linux says to "file/" and "file/."), and a link there
    // is followed whoever asks.
    const last = onlyDots(path, end), through = last && end < n;
    if (!child) return last ? {mnt, node: null, parent: node, name: part, up: mnt} : E.NOENT;
    if (child instanceof Link && (!last || how & WALK.FOLLOW || through)) {
      if (how & WALK.NO_SYMLINKS || mnt.flags & MNT.NOSYMFOLLOW) return E.LOOP;
      const leap = child.leap;
      if (leap) {
        // It leads to what something holds, not along a path: the walk goes on from there.
        if (how & WALK.NO_MAGICLINKS) return E.LOOP;
        const to = leap();
        if (typeof to === 'number') return to;
        if (how & WALK.NO_XDEV && to.mnt && to.mnt !== mnt) return E.XDEV;
        if (!to.node || !to.mnt) return last && !through ? {mnt, node: null, parent: node, name: part, up: mnt, held: to.held} : E.NOTDIR;
        if (scope) return E.XDEV;
        up = mnt, parent = node, name = part;
        ({mnt, node} = to as Place);
        held = to.held;
        continue;
      }
      const target = child.target;
      if (target === '') return E.NOENT;
      // The link's target from the directory it is in, then what comes after it.
      return walk(who, last && !through ? target : target + path.slice(end), {mnt, node}, last ? how | WALK.FOLLOW : how, scope, depth + 1);
    }
    if (through && !(child instanceof Dir)) return E.NOTDIR;
    up = mnt, parent = node, name = part;
    if (child.covered) {
      ({mnt, node} = down(mnt, child));
      if (mnt !== up && how & WALK.NO_XDEV) return E.XDEV;
    } else node = child;
    // (One made as it is looked at, /proc's, lies where it was found.)
    if (node instanceof Dir && node.parent === undefined && node !== mnt.root) { node.parent = parent; node.name = part; }
  }
  if (how & WALK.DOWN) ({mnt, node} = down(mnt, node));
  if (!parent) {
    // It came to no name in a directory ("/", ".", ".."): what it lies in, as far as that is known.
    const d = node === mnt.root ? mnt.point ?? node : node;
    parent = (d instanceof Dir ? d.parent : mnt.pointDir) ?? (node instanceof Dir ? node : mnt.pointDir!);
    name = (d instanceof Dir ? d.name : mnt.pointName) ?? '/';
    up = node === mnt.root ? mnt.parent ?? mnt : mnt;
  }
  return held === undefined ? {mnt, node, parent, name, up} : {mnt, node, parent, name, up, held};
}

/**
 * Where `node` of `mnt` is, as one whose root is `root` names it: its names up to that root, through each mount to
 * what it covers. One that is not a directory is named by the directory and the name it was reached by (`dir`,
 * `name`). What was removed since is said to be ("(deleted)"); what lies under no name `root` can reach (another
 * namespace's, a mount taken out) is named from as far up as it goes, after `beyond`.
 */
export function pathOf(root: Place, mnt: Mount, node: Entry, dir: Dir | null = null, name = '', beyond = ''): string {
  const names: string[] = [];
  let gone = false, reached = false, d: Entry | null = node;
  if (!(d instanceof Dir) && d !== mnt.root) {
    if (!dir) return beyond + '/';
    names.push(name);
    gone = dir.entries.get(name) !== node;
    d = dir;
  }
  for (let hops = 0; d && hops < 4096; hops++) {
    if (mnt === root.mnt && d === root.node) { reached = true; break; }
    if (d === mnt.root) {
      if (!mnt.parent || !mnt.point) break;
      if (mnt.point instanceof Dir) d = mnt.point;
      else { names.push(mnt.pointName); d = mnt.pointDir; }
      mnt = mnt.parent;
      continue;
    }
    if (!(d instanceof Dir) || !d.parent) break;
    if (d.lies === false) gone = true;
    names.push(d.name ?? '');
    d = d.parent;
  }
  return `${reached ? '' : beyond}/${names.reverse().join('/')}${gone ? ' (deleted)' : ''}`;
}

/**
 * A tree and the first look at it: the root file system as its host fills it, before any process runs, and reads it
 * after (by paths from its root, through whatever the kernel mounted there). With /dev, the devices every program
 * looks for, a file system of its own mounted on it.
 */
export class Vfs {
  declare readonly root: Dir;
  /** The mount of the root tree: the first namespace's root (mount.ts), and where a path here is walked from. */
  declare readonly mount: Mount;
  declare readonly devices: Mount;
  declare readonly terminal: Device;
  /** What it holds of its files' bytes that their loaders can give again, and who keeps some of them (Loaded). */
  declare readonly loaded: Loaded;
  declare readonly who: Walker;
  constructor(root = new Dir()) {
    this.root = root;
    this.loaded = this.root.loaded = {files: new Set(), keepers: new Set()};
    this.mount = new Mount(new Super('overlay', 0x794c7630, this.root));
    this.who = {root: {mnt: this.mount, node: this.root}, cred: null};
    for (const d of ['/dev', '/tmp', '/root', '/proc', '/sys', '/etc']) this.mkdirp(d);
    const dev = new Dir();
    const devices = new Super('devtmpfs', 0x01021994, dev);
    devices.options = 'mode=755';
    this.devices = new Mount(devices, dev, MNT.NOSUID);
    attach(this.devices, this.mount, this.root.entries.get('dev')!, this.root, 'dev');
    for (const [name, rdev] of [['null', 0x103], ['zero', 0x105], ['full', 0x107], ['random', 0x108], ['urandom', 0x109], ['tty', 0x500], ['ptmx', 0x502]] as const) dev.entries.set(name, device(rdev, 0o666));
    // The terminal the console is (its own name, as ttyname finds it: /proc/self/fd/0's link, the same file): opened,
    // the console again; the console's stat is its.
    this.terminal = new Device(0x8800, () => new Uint8Array(0), (b) => b.length);
    this.terminal.mode = S_IFCHR | 0o620;
    dev.entries.set('pts', new Dir());
    dev.nlink++;
  }

  /** The place `from` is: a path from the root, or a directory of the root's tree. */
  #place(from: string | Dir): Place | number {
    if (typeof from !== 'string') return {mnt: this.mount, node: from};
    const r = walk(this.who, from, this.who.root);
    return typeof r === 'number' ? r : r.node ? {mnt: r.mnt, node: r.node} : E.NOENT;
  }

  /** As `walk`, from the root's tree: `from` a path from the root, or a directory of that tree. */
  walk(path: string, from: string | Dir = '/', follow = true): Found | number {
    const at = from === '/' ? this.who.root : this.#place(from);
    return typeof at === 'number' ? at : walk(this.who, path, at, follow ? WALK.FOLLOW : 0);
  }

  /** `walk`, its errno thrown: {node, parent, name}, node null when only the last name is missing (useful for creation). */
  resolve(path: string, cwd: string | Dir = '/', follow = true): Found {
    const r = this.walk(path, cwd, follow);
    return typeof r === 'number' ? fail(r) : r;
  }

  /** The node at `path`, or the errno its lookup fails with, given back. */
  find(path: string, cwd: string | Dir = '/', follow = true): Entry | number {
    const r = this.walk(path, cwd, follow);
    return typeof r === 'number' ? r : r.node ?? E.NOENT;
  }

  lookup(path: string, cwd: string | Dir = '/', follow = true): Entry {
    const r = this.find(path, cwd, follow);
    return typeof r === 'number' ? fail(r) : r;
  }

  mkdirp(path: string): Dir {
    let at: Place = this.who.root;
    for (const part of path.split('/').filter(Boolean)) {
      const dir = at.node as Dir;
      let next = dir.entries.get(part);
      if (!next) { next = new Dir(); dir.entries.set(part, next); dir.nlink++; }
      at = down(at.mnt, next);
      if (!(at.node instanceof Dir)) return fail(E.NOTDIR);
    }
    return at.node as Dir;
  }

  writeFile(path: string, bytes: Uint8Array | string, mode = 0o644): File {
    const at = path.lastIndexOf('/');
    const dir = this.mkdirp(path.slice(0, at));
    const file = new File(typeof bytes === 'string' ? new TextEncoder().encode(bytes) : bytes, mode);
    dir.entries.set(path.slice(at + 1), file);
    return file;
  }

  /** The file at `path` (as readFile fails where something else is). */
  file(path: string, cwd: string | Dir = '/'): File {
    const node = this.lookup(path, cwd);
    return node instanceof File ? node : fail(node.isDir ? E.ISDIR : E.INVAL);
  }

  /** The directory at `path`. */
  dir(path: string, cwd: string | Dir = '/'): Dir {
    const node = this.lookup(path, cwd);
    return node instanceof Dir ? node : fail(E.NOTDIR);
  }

  readFile(path: string, cwd: string | Dir = '/'): Uint8Array {
    return this.file(path, cwd).bytes();
  }

  symlink(target: string, path: string): void {
    const at = path.lastIndexOf('/');
    this.mkdirp(path.slice(0, at)).entries.set(path.slice(at + 1), new Link(target));
  }
}

/** `m` put on `point` of `parent` (which lies in `dir` as `name`): a walk that comes there is in `m` from now on. */
export function attach(m: Mount, parent: Mount, point: Entry, dir: Dir | null, name: string): void {
  m.parent = parent;
  m.point = point;
  m.pointDir = dir;
  m.pointName = name;
  m.space = parent.space;
  parent.children.add(m);
  (point.covered ??= []).push(m);
}

/** `m` taken off what it covers (what is mounted in it stays in it). */
export function detach(m: Mount): void {
  const over = m.point?.covered;
  if (over) {
    over.splice(over.indexOf(m), 1);
    if (!over.length) m.point!.covered = null;
  }
  m.parent?.children.delete(m);
  m.parent = m.point = m.pointDir = null;
}

/** Adapt the VFS to an image reader without loading file contents. */
export function mountTarget(vfs: Vfs) {
  const place = (path: string): [Dir, string] => {
    const at = path.lastIndexOf('/');
    return [vfs.mkdirp(path.slice(0, at) || '/'), path.slice(at + 1)];
  };
  function fileAt(dir: Dir, name: string, mode: number, size: number, read: () => Uint8Array, origin: string, ownership?: 'owned'): File {
    const file = new File(undefined, mode, read, ownership);
    file.size = size;
    file.origin = origin;
    dir.entries.set(name, file);
    return file;
  }
  function hardlinkAt(dir: Dir, name: string, file: File): void {
    dir.entries.set(name, file);
    file.nlink++;
  }
  return {
    directory(path: string, mode: number): Dir {
      const dir = vfs.mkdirp(path);
      dir.mode = (dir.mode & ~0o7777) | mode;
      return dir;
    },
    parent: (path: string): Dir => vfs.mkdirp(path),
    hasAt: (dir: Dir, name: string): boolean => dir.entries.has(name),
    symlinkAt(dir: Dir, name: string, target: string): void { dir.entries.set(name, new Link(target)); },
    fileAt, hardlinkAt,
    // One explicit named file (for example Muk) has no directory inventory.
    file(path: string, mode: number, size: number, read: () => Uint8Array, origin: string, ownership?: 'owned'): File {
      return fileAt(...place(path), mode, size, read, origin, ownership);
    },
    hardlink(file: File, path: string): void { hardlinkAt(...place(path), file); },
  };
}

/**
 * A file of the root given with its bytes (`root`: a hot program, its bytes the root's own, checked against the
 * root's digest of them): put in the root's node, so every name of it (a hard link) is still the one file, and its
 * bytes are not read from its pack. Anything else given is written over the root, as it is given.
 */
export function provide(vfs: Vfs, {path, bytes, mode = 0o644, root = false}: {path: string; bytes: Uint8Array; mode?: number; root?: boolean}): File {
  if (root) {
    let node = null;
    try { node = vfs.lookup(path, '/', false); } catch { /* not in the root: written */ }
    if (node instanceof File && node.origin && node.version === 0 && node.size === bytes.length) { node.given(bytes); return node; }
  }
  return vfs.writeFile(path, bytes, mode);
}

