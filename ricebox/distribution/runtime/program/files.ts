// The files a caller lends one program: bytes in memory, and the descriptors by which the program knows them.

/** A system call's refusal, by its Linux number. */
export class Refused extends Error {
  readonly errno: number;
  constructor(errno: number) { super(`errno ${errno}`); this.name = 'Refused'; this.errno = errno; }
}
export const E = {BADF: 9, ACCES: 13, FAULT: 14, INVAL: 22, FBIG: 27, NOSPC: 28} as const;

/** The most a file holds: one array, as long as every engine this runs on gives one. */
const LONGEST = 2 ** 31 - 1;

export class File {
  #bytes: Uint8Array;
  #size: number;
  /** Whether `#bytes` is this file's own to change: what it was made with is the caller's until it is written. */
  #own = false;
  constructor(bytes: Uint8Array = new Uint8Array(0)) { this.#bytes = bytes; this.#size = bytes.length; }
  get size(): number { return this.#size; }
  /** What it holds now, a copy. */
  bytes(): Uint8Array { return this.#bytes.slice(0, this.#size); }
  /** Up to `length` bytes from `at`, a view good until the next write. */
  read(at: number, length: number): Uint8Array { return this.#bytes.subarray(Math.min(at, this.#size), Math.min(at + length, this.#size)); }
  write(at: number, bytes: Uint8Array): void {
    const end = at + bytes.length;
    if (end > LONGEST) throw new Refused(E.FBIG);
    if (!this.#own || end > this.#bytes.length) {
      // Twice the room each time it is full, so that writing it to its end a piece at a time stays linear.
      const room = end > this.#bytes.length ? Math.min(LONGEST, Math.max(end, this.#size * 2, 64)) : this.#size;
      let grown: Uint8Array;
      try { grown = new Uint8Array(room); } catch { throw new Refused(E.NOSPC); }
      grown.set(this.#bytes.subarray(0, this.#size));
      this.#bytes = grown;
      this.#own = true;
    }
    this.#bytes.set(bytes, at);
    this.#size = Math.max(this.#size, end);
  }
}

/** open(2)'s flags that matter to a file already open. */
export const O = {RDONLY: 0, WRONLY: 1, RDWR: 2, APPEND: 0x400} as const;

/** A file opened: how it may be used, and where the next read or write begins. Descriptors made from one share it. */
export class Description {
  readonly file: File;
  readonly flags: number;
  offset = 0;
  constructor(file: File, flags: number = O.RDONLY) { this.file = file; this.flags = flags; }
  get readable(): boolean { const how = this.flags & 3; return how === O.RDONLY || how === O.RDWR; }
  get writable(): boolean { const how = this.flags & 3; return how === O.WRONLY || how === O.RDWR; }
}

/** How many descriptors a program may have (RLIMIT_NOFILE as a shell gives it). */
const DESCRIPTORS = 1024;

export class FdTable {
  readonly #slots = new Map<number, {description: Description; cloexec: boolean}>();
  get(fd: number): Description | undefined { return this.#slots.get(fd)?.description; }
  /** `description` as `fd`, in place of what was there. */
  set(fd: number, description: Description, {cloexec = false} = {}): this {
    if (!Number.isInteger(fd) || fd < 0 || fd >= DESCRIPTORS) throw new Refused(E.BADF);
    this.#slots.set(fd, {description, cloexec});
    return this;
  }
  close(fd: number): boolean { return this.#slots.delete(fd); }
  /** dup2: the same number twice changes nothing, not even close-on-exec. */
  duplicate(from: number, to: number): void {
    const description = this.get(from);
    if (!description) throw new Refused(E.BADF);
    if (from !== to) this.set(to, description);
  }
  /** What a program started with this table has: its own descriptors, less those closed on exec, of the same descriptions. */
  inherited(): FdTable {
    const table = new FdTable();
    for (const [fd, {description, cloexec}] of this.#slots) if (!cloexec) table.set(fd, description);
    return table;
  }
}
