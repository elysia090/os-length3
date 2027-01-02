/** A file tree the host owns and lends to a guest. Contents may be fetched
 * when they are first read. Nothing here knows how the guest reaches it. */
export const TYPE = Object.freeze({mask: 0o170000, socket: 0o140000, link: 0o120000, file: 0o100000, directory: 0o040000});

export class TreeError extends Error {
  readonly code: number;
  constructor(code: number) { super('file error ' + code); this.code = code; }
}
export const ERROR = Object.freeze({missing: 2, io: 5, bad: 9, exists: 17, notDirectory: 20, directory: 21, invalid: 22, large: 27, readOnly: 30, notEmpty: 39, unsupported: 95});

type Load = () => Uint8Array | Promise<Uint8Array>;
export class TreeNode {
  /** Type and permission bits. */
  mode: number;
  uid = 0;
  gid = 0;
  device = 0;
  links = 1;
  /** Milliseconds since 1970. */
  modified: number;
  changed: number;
  /** Counts the changes of contents or attributes. */
  version = 0;
  readonly id: number;
  readonly children: Map<string, TreeNode> | null;
  /** Where it was put last; no directory once that name went. */
  parent: TreeNode | null = null;
  name = '';
  target = '';
  #size = 0;
  #data: Uint8Array | null = null;
  #load: Load | null = null;
  /** Where contents nobody changed came from. */
  #origin: Load | null = null;
  #loading: Promise<Uint8Array> | null = null;

  constructor(id: number, mode: number, now: number) {
    this.id = id;
    this.mode = mode;
    this.modified = this.changed = now;
    this.children = this.type === TYPE.directory ? new Map() : null;
  }
  get type() { return this.mode & TYPE.mask; }
  get size() { return this.children ? 4096 : this.type === TYPE.link ? new TextEncoder().encode(this.target).length : this.#size; }

  lazy(size: number, load: Load) { this.#size = size; this.#data = null; this.#load = this.#origin = load; }
  replace(bytes: Uint8Array) { this.#data = bytes; this.#size = bytes.length; this.#load = this.#origin = null; }

  /** The whole contents: at once when they are here, otherwise once they are fetched. */
  contents(): Uint8Array | Promise<Uint8Array> {
    if (this.#data) return this.#data.subarray(0, this.#size);
    if (!this.#load) return this.#data = new Uint8Array(0);
    if (this.#loading) return this.#loading;
    const accept = (bytes: Uint8Array) => {
      // A truncation may have ended the wait for these bytes.
      if (!this.#load) return this.#data!.subarray(0, this.#size);
      if (bytes.length !== this.#size) throw new TreeError(ERROR.io);
      this.#load = null;
      return this.#data = bytes;
    };
    const loaded = this.#load();
    if (loaded instanceof Uint8Array) return accept(loaded);
    return this.#loading = loaded.then(accept).finally(() => { this.#loading = null; });
  }
  /** Give back contents that can be fetched again. How many bytes went. */
  forget(): number {
    const bytes = this.held;
    if (!bytes || !this.#origin) return 0;
    this.lazy(this.#size, this.#origin);
    return bytes;
  }
  get held() { return this.#data?.byteLength ?? 0; }

  /** Room for `size` bytes, zero where nothing was written. Contents must be here. */
  resize(size: number) {
    if (size > 2 ** 31) throw new TreeError(ERROR.large);
    if (size === 0) { this.replace(new Uint8Array(0)); return; }
    const old = this.contents() as Uint8Array;
    this.#origin = null;
    const space = this.#data!;
    if (size > space.length || space.buffer.byteLength !== space.length || this.version === 0) {
      const grown = new Uint8Array(size > old.length ? Math.max(size, Math.min(2 * old.length, old.length + (1 << 24))) : size);
      grown.set(old.subarray(0, size));
      this.#data = grown;
    } else if (size < old.length) space.fill(0, size, old.length);
    this.#size = size;
  }
  write(at: number, bytes: Uint8Array) {
    if (this.version === 0 || at + bytes.length > this.#size) this.resize(Math.max(this.#size, at + bytes.length));
    this.#origin = null;
    this.#data!.set(bytes, at);
  }
}

/** A path as its directory and its last name. */
function split(path: string): [string, string] {
  const at = path.lastIndexOf('/');
  return [path.slice(0, Math.max(0, at)), path.slice(at + 1)];
}

export class FileTree {
  readonly root: TreeNode;
  /** Grows with every change, by whichever side. */
  changes = 0;
  /** Told each name something changed at, before what is there is looked at again. No directory: a file changed that
   * has other names than the one known. */
  changed: ((dir: TreeNode | null, name: string) => void) | null = null;
  readonly now: () => number;
  #next = 1;
  constructor(now: () => number = Date.now) {
    this.now = now;
    this.root = this.node(TYPE.directory | 0o755);
    this.root.links = 2;
  }
  node(mode: number) { return new TreeNode(this.#next++, mode, this.now()); }
  get nodes() { return this.#next - 1; }

  touch(node: TreeNode, contents = true) {
    node.version++;
    this.changes++;
    if (!node.children && node.links) this.changed?.(node.links > 1 ? null : node.parent, node.name);
    node.changed = this.now();
    if (contents) node.modified = node.changed;
  }
  child(dir: TreeNode, name: string) {
    if (!dir.children) throw new TreeError(ERROR.notDirectory);
    return dir.children.get(name);
  }
  add(dir: TreeNode, name: string, node: TreeNode) {
    if (this.child(dir, name)) throw new TreeError(ERROR.exists);
    if (!name || name === '.' || name === '..' || name.includes('/') || name.includes('\0')) throw new TreeError(ERROR.invalid);
    dir.children!.set(name, node);
    node.parent = dir;
    node.name = name;
    if (node.children) { node.links = 2; dir.links++; }
    this.touch(dir);
    this.changed?.(dir, name);
    return node;
  }
  link(dir: TreeNode, name: string, node: TreeNode) {
    if (node.children) throw new TreeError(1);
    this.add(dir, name, node);
    node.links++;
    this.touch(node, false);
  }
  remove(dir: TreeNode, name: string, directory: boolean) {
    const node = this.child(dir, name);
    if (!node) throw new TreeError(ERROR.missing);
    if (directory !== !!node.children) throw new TreeError(directory ? ERROR.notDirectory : ERROR.directory);
    if (node.children?.size) throw new TreeError(ERROR.notEmpty);
    this.#drop(dir, name, node);
    return node;
  }
  #drop(dir: TreeNode, name: string, node: TreeNode) {
    dir.children!.delete(name);
    if (node.children) { dir.links--; node.links = 0; } else node.links--;
    if (node.parent === dir && node.name === name) node.parent = null;
    this.changed?.(dir, name);
    this.touch(dir);
    this.touch(node, false);
  }
  move(from: TreeNode, name: string, to: TreeNode, as: string) {
    const node = this.child(from, name), old = this.child(to, as);
    if (!node) throw new TreeError(ERROR.missing);
    if (node === old) return;
    for (let up: TreeNode | null = to; up; up = up.parent) if (up === node) throw new TreeError(ERROR.invalid);
    if (old) {
      if (!!old.children !== !!node.children) throw new TreeError(old.children ? ERROR.directory : ERROR.notDirectory);
      if (old.children?.size) throw new TreeError(ERROR.notEmpty);
      this.#drop(to, as, old);
    }
    from.children!.delete(name);
    to.children!.set(as, node);
    if (node.children) { from.links--; to.links++; }
    if (node.parent === from && node.name === name) { node.parent = to; node.name = as; }
    this.changed?.(from, name);
    this.changed?.(to, as);
    this.touch(from);
    if (to !== from) this.touch(to);
    this.touch(node, false);
  }

  /** The node at an absolute path, links not followed. */
  find(path: string): TreeNode | undefined {
    let node: TreeNode | undefined = this.root;
    for (const name of path.split('/')) if (name && name !== '.') node = node?.children?.get(name);
    return node;
  }
  /** The directory at a path, made with its parents where missing. */
  directory(path: string, mode?: number): TreeNode {
    let node = this.root;
    for (const name of path.split('/')) if (name) node = this.child(node, name) ?? this.add(node, name, this.node(TYPE.directory | 0o755));
    if (!node.children) throw new TreeError(ERROR.notDirectory);
    if (mode !== undefined) node.mode = TYPE.directory | (mode & 0o7777);
    return node;
  }
  /** Put a file at a path. What was there and is not a directory goes. */
  put(path: string, bytes: Uint8Array, mode = 0o644): TreeNode {
    const [parent, name] = split(path), dir = this.directory(parent);
    let node = this.child(dir, name);
    if (node && node.type !== TYPE.file) { this.remove(dir, name, false); node = undefined; }
    node ??= this.add(dir, name, this.node(TYPE.file | (mode & 0o7777)));
    node.mode = TYPE.file | (mode & 0o7777);
    node.replace(bytes.slice());
    this.touch(node);
    return node;
  }
  symlink(path: string, target: string) {
    const [parent, name] = split(path), node = this.node(TYPE.link | 0o777);
    node.target = target;
    return this.add(this.directory(parent), name, node);
  }
  /** Remove whatever is at a path, with all below it. */
  discard(path: string) {
    const [parent, name] = split(path), dir = this.find(parent);
    const node = dir?.children?.get(name);
    if (dir && node) this.#drop(dir, name, node);
    return !!node;
  }
}
