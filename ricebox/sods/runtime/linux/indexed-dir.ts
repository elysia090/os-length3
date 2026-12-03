// A mounted immutable directory and one mutable namespace overlay. Looking
// through a name is not a change, and opening a directory is not enumeration.
import {Dir, Entries, File, Link, type Entry} from './fs.ts';

interface IndexedNames {
  readonly size: number;
  find(name: string): Entry | undefined;
  /** All base names after the cursor, in the Linux facade's JS name order. */
  names(after?: string): Iterable<string>;
}

class IndexedEntries extends Entries {
  #base: IndexedNames | null;
  readonly #whiteouts = new Set<string>();
  readonly #overlays = new Set<string>();
  #count: number;
  constructor(owner: Dir, base: IndexedNames) {
    super(owner);
    this.#base = base;
    this.#count = base.size;
  }
  override get(name: string): Entry | undefined {
    const have = super.get(name);
    if (have || !this.#base || this.#whiteouts.has(name)) return have;
    const found = this.#base.find(name);
    return found && this.reveal(name, found);
  }
  override has(name: string): boolean { return this.get(name) !== undefined; }
  override get size(): number { return this.#count; }
  override set(name: string, entry: Entry): this {
    if (!this.get(name)) { this.#overlays.add(name); this.#count++; }
    return super.set(name, entry);
  }
  override delete(name: string): boolean {
    if (!this.get(name)) return false;
    this.#whiteouts.add(name);
    this.#overlays.delete(name);
    this.#count--;
    return super.delete(name);
  }
  override clear(): void {
    // Only materialized directories can be open or observed as lying here.
    // Dropping the base is a whiteout for the rest, not a request for all names.
    this.#base = null;
    this.#whiteouts.clear();
    super.clear();
    this.#overlays.clear();
    this.#count = 0;
  }
  override *keys(): MapIterator<string> {
    if (this.#base) for (const name of this.#base.names()) if (!this.#whiteouts.has(name)) yield name;
    yield* this.#overlays;
  }
  override *values(): MapIterator<Entry> {
    for (const name of this.keys()) { const node = this.get(name); if (node) yield node; }
  }
  override *entries(): MapIterator<[string,Entry]> {
    for (const name of this.keys()) { const node = this.get(name); if (node) yield [name, node]; }
  }
  override [Symbol.iterator](): MapIterator<[string,Entry]> { return this.entries(); }
  override forEach(visit: (entry: Entry, key: string, map: Map<string, Entry>) => void, receiver?: unknown): void {
    for (const [name,node] of this) visit.call(receiver, node, name, this);
  }

  /** Merge a checked base cursor with changed names. Listing k rows does not
   * build the remaining base nodes or ask for untouched leaf pages. */
  *after(name?: string): IterableIterator<string> {
    const base = this.#base?.names(name)[Symbol.iterator]();
    const more = [...this.#overlays].filter(x => name === undefined || x > name).sort();
    let i = 0, a = base?.next();
    const advance = () => {
      while (a && !a.done && this.#whiteouts.has(a.value)) a = base?.next();
    };
    while (i < more.length || a && !a.done) {
      advance();
      const b = more[i];
      if (a && !a.done && (b === undefined || a.value < b)) {
        yield a.value;
        a = base?.next();
      } else if (b !== undefined) {
        yield b; i++;
      }
    }
  }
}

class IndexedDirectory extends Dir {
  readonly #indexed: IndexedEntries;
  constructor(mode: number, links: number, names: IndexedNames) {
    super(mode);
    this.nlink = links;
    this.#indexed = new IndexedEntries(this, names);
  }
  override get entries(): Map<string, Entry> { return this.#indexed; }
}

/** A reader supplies authenticated metadata and owned file bytes; Sods alone
 * constructs the inodes and their mutable overlay. Creating a node never asks
 * the reader for file contents or the rest of a directory. */
export const indexedMount = {
  directory({mode, nlink}: {mode: number; nlink: number}, mtime: number, names: IndexedNames): Dir {
    const dir = new IndexedDirectory(mode, nlink, names);
    dir.mtime = mtime;
    return dir;
  },
  link(target: string, mtime: number): Link {
    const link = new Link(target);
    link.mtime = mtime;
    return link;
  },
  file({mode, nlink, size, origin}: {mode: number; nlink: number; size: number; origin: string},
      mtime: number, owned: () => Uint8Array): File {
    const file = new File(undefined, mode, owned, 'owned');
    file.origin = origin;
    file.nlink = nlink;
    file.size = size;
    file.mtime = mtime;
    return file;
  },
  namesAfter(entries: Map<string, Entry>, after?: string): IterableIterator<string> | undefined {
    return entries instanceof IndexedEntries ? entries.after(after) : undefined;
  },
};
