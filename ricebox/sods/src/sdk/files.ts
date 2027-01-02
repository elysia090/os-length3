/** A host file tree as a virtio 9P2000.L file server, which every Linux
 * mounts with `mount -t 9p -o trans=virtio,version=9p2000.L NAME DIR`. */
import type {Bytes} from './contracts.ts';
import type {Device, DeviceRequest} from './devices.ts';
import {ERROR, FileTree, TreeError, TreeNode, TYPE} from './tree.ts';

const T = {error: 7, statfs: 8, open: 12, create: 14, symlink: 16, mknod: 18, rename: 20, readlink: 22, getattr: 24, setattr: 26,
  xattrwalk: 30, xattrcreate: 32, readdir: 40, fsync: 50, lock: 52, getlock: 54, link: 70, mkdir: 72, renameat: 74,
  unlinkat: 76, version: 100, attach: 104, flush: 108, walk: 110, read: 116, write: 118, clunk: 120, remove: 122} as const;
const decoder = new TextDecoder(), encoder = new TextEncoder();
const LARGEST = 512 << 10;

class Reader {
  readonly view: DataView;
  readonly bytes: Bytes;
  at = 7;
  constructor(bytes: Bytes) { this.bytes = bytes; this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length); }
  u8() { return this.view.getUint8(this.at++); }
  u16() { this.at += 2; return this.view.getUint16(this.at - 2, true); }
  u32() { this.at += 4; return this.view.getUint32(this.at - 4, true); }
  u64() { this.at += 8; return Number(this.view.getBigUint64(this.at - 8, true)); }
  text() { const n = this.u16(); this.at += n; return decoder.decode(this.bytes.subarray(this.at - n, this.at)); }
}
class Writer {
  #bytes = new Uint8Array(256);
  #view = new DataView(this.#bytes.buffer);
  at = 7;
  room(n: number) {
    if (this.at + n > this.#bytes.length) {
      const grown = new Uint8Array(Math.max(2 * this.#bytes.length, this.at + n));
      grown.set(this.#bytes.subarray(0, this.at));
      this.#bytes = grown; this.#view = new DataView(grown.buffer);
    }
    return this;
  }
  u8(v: number) { this.room(1); this.#view.setUint8(this.at++, v); return this; }
  u16(v: number) { this.room(2); this.#view.setUint16(this.at, v, true); this.at += 2; return this; }
  u32(v: number) { this.room(4); this.#view.setUint32(this.at, v, true); this.at += 4; return this; }
  u64(v: number) { this.room(8); this.#view.setBigUint64(this.at, BigInt(v), true); this.at += 8; return this; }
  raw(b: Uint8Array) { this.room(b.length); this.#bytes.set(b, this.at); this.at += b.length; return this; }
  text(s: string) { const b = encoder.encode(s); return this.u16(b.length).raw(b); }
  time(ms: number) { return this.u64(Math.floor(ms / 1000)).u64(Math.round(ms % 1000 * 1e6)); }
  patch(at: number, v: number) { this.#view.setUint32(at, v, true); }
  finish(type: number, tag: number) {
    this.#view.setUint32(0, this.at, true); this.#view.setUint8(4, type); this.#view.setUint16(5, tag, true);
    return this.#bytes.subarray(0, this.at);
  }
}

interface Fid { node: TreeNode; dir: TreeNode | null; name: string; listing: [string, TreeNode][] | null }
export interface FileServer extends Device {
  /** The guest's open handles, to continue with after a saved machine is resumed. */
  handles(): [fid: number, path: string][];
  restore(handles: readonly [number, string][]): void;
}
export interface FileServerOptions { name: string; tree: FileTree; readOnly?: boolean }

export function virtioFiles({name, tree, readOnly = false}: FileServerOptions): FileServer {
  const tag = encoder.encode(name), config = new Uint8Array(2 + tag.length);
  if (!tag.length || tag.length > 31) throw new RangeError('file server name');
  new DataView(config.buffer).setUint16(0, tag.length, true);
  config.set(tag, 2);
  const fids = new Map<number, Fid>();
  const held = (id: number) => { const fid = fids.get(id); if (!fid) throw new TreeError(ERROR.bad); return fid; };
  const writable = () => { if (readOnly) throw new TreeError(ERROR.readOnly); };
  const qid = (out: Writer, node: TreeNode) =>
    out.u8(node.children ? 0x80 : node.type === TYPE.link ? 2 : 0).u32(node.version >>> 0).u64(node.id);
  const dirOf = (fid: Fid) => { if (!fid.node.children) throw new TreeError(ERROR.notDirectory); return fid.node; };

  function make(dir: TreeNode, name: string, mode: number, gid: number) {
    writable();
    const node = tree.node(mode);
    node.gid = gid;
    return tree.add(dir, name, node);
  }
  function reply(type: number, r: Reader, w: Writer): void | Promise<void> {
    switch (type) {
      case T.version: {
        const size = Math.min(r.u32(), LARGEST), version = r.text();
        fids.clear();
        w.u32(size).text(version === '9P2000.L' ? version : 'unknown');
        return;
      }
      case T.attach: {
        fids.set(r.u32(), {node: tree.root, dir: null, name: '', listing: null});
        qid(w, tree.root);
        return;
      }
      case T.flush: return;
      case T.statfs: {
        const blocks = 1 << 24;
        w.u32(0x01021997).u32(4096).u64(blocks).u64(blocks).u64(blocks).u64(1 << 24).u64((1 << 24) - tree.nodes).u64(1).u32(255);
        return;
      }
      case T.walk: {
        const from = held(r.u32()), to = r.u32(), count = r.u16();
        let at: Fid = {...from, listing: null};
        const reached: TreeNode[] = [];
        for (let i = 0; i < count; i++) {
          const name = r.text();
          const next = name === '..' ? at.node.parent ?? at.node : at.node.children?.get(name);
          if (!next) { if (!i) throw new TreeError(at.node.children ? ERROR.missing : ERROR.notDirectory); break; }
          at = {node: next, dir: at.node, name, listing: null};
          reached.push(next);
        }
        if (reached.length === count) fids.set(to, at);
        w.u16(reached.length);
        for (const node of reached) qid(w, node);
        return;
      }
      case T.open: {
        const fid = held(r.u32()), flags = r.u32();
        const WRITE = 3, TRUNCATE = 0o1000;
        if (flags & (WRITE | TRUNCATE)) {
          writable();
          if (fid.node.children) throw new TreeError(ERROR.directory);
          if (flags & TRUNCATE) { fid.node.resize(0); tree.touch(fid.node); }
        }
        fid.listing = null;
        qid(w, fid.node).u32(0);
        return;
      }
      case T.create: {
        const fid = held(r.u32()), name = r.text(), flags = r.u32(), mode = r.u32(), gid = r.u32(), dir = dirOf(fid);
        let node = dir.children!.get(name);
        if (!node) node = make(dir, name, TYPE.file | (mode & 0o7777), gid);
        else if (flags & 0o200) throw new TreeError(ERROR.exists);
        Object.assign(fid, {node, dir, name, listing: null});
        qid(w, node).u32(0);
        return;
      }
      case T.symlink: {
        const dir = dirOf(held(r.u32())), name = r.text(), target = r.text(), gid = r.u32();
        const node = make(dir, name, TYPE.link | 0o777, gid);
        node.target = target;
        qid(w, node);
        return;
      }
      case T.mknod: {
        const dir = dirOf(held(r.u32())), name = r.text(), mode = r.u32(), major = r.u32(), minor = r.u32(), gid = r.u32();
        const node = make(dir, name, mode & TYPE.mask ? mode : TYPE.file | mode, gid);
        node.device = major << 8 | minor;
        qid(w, node);
        return;
      }
      case T.mkdir: {
        const dir = dirOf(held(r.u32())), name = r.text(), mode = r.u32(), gid = r.u32();
        qid(w, make(dir, name, TYPE.directory | (mode & 0o7777), gid));
        return;
      }
      case T.readlink: {
        const {node} = held(r.u32());
        if (node.type !== TYPE.link) throw new TreeError(ERROR.invalid);
        w.text(node.target);
        return;
      }
      case T.getattr: {
        const {node} = held(r.u32());
        const BASIC = 0x7ff;
        w.u64(BASIC);
        qid(w, node).u32(node.mode).u32(node.uid).u32(node.gid).u64(node.links).u64(node.device)
          .u64(node.size).u64(4096).u64(Math.ceil(node.size / 512))
          .time(node.modified).time(node.modified).time(node.changed).time(0).u64(0).u64(0);
        return;
      }
      case T.setattr: {
        const {node} = held(r.u32()), valid = r.u32(), mode = r.u32(), uid = r.u32(), gid = r.u32(), size = r.u64();
        writable();
        r.at += 16; // the time of the last access is not kept
        const modified = r.u64() * 1000 + r.u64() / 1e6;
        const finish = () => {
          if (valid & 8) {
            if (node.type !== TYPE.file) throw new TreeError(node.children ? ERROR.directory : ERROR.invalid);
            node.resize(size);
          }
          if (valid & 1) node.mode = node.type | (mode & 0o7777);
          if (valid & 2) node.uid = uid;
          if (valid & 4) node.gid = gid;
          tree.touch(node, !!(valid & 8));
          if (valid & 32) node.modified = valid & 256 ? modified : tree.now();
        };
        const here = valid & 8 && size && node.type === TYPE.file ? node.contents() : null;
        return here instanceof Promise ? here.then(finish) : finish();
      }
      case T.xattrwalk: case T.xattrcreate: throw new TreeError(ERROR.unsupported);
      case T.readdir: {
        const fid = held(r.u32()), offset = r.u64(), count = r.u32(), dir = dirOf(fid);
        // One listing per handle: entries that go or come do not move the others.
        if (!offset || !fid.listing) fid.listing = [['.', dir], ['..', dir.parent ?? dir], ...dir.children!];
        const start = w.at;
        w.u32(0);
        for (let i = offset; i < fid.listing.length; i++) {
          const [name, node] = fid.listing[i]!, before = w.at;
          qid(w, node).u64(i + 1).u8(node.type >> 12).text(name);
          if (w.at - start - 4 > count) { w.at = before; break; }
        }
        w.patch(start, w.at - start - 4);
        return;
      }
      case T.read: {
        const {node} = held(r.u32()), at = r.u64(), count = r.u32();
        if (node.children) throw new TreeError(ERROR.directory);
        const give = (bytes: Uint8Array) => {
          const part = bytes.subarray(Math.min(at, bytes.length), at + count);
          w.u32(part.length).raw(part);
        };
        const bytes = node.contents();
        return bytes instanceof Promise ? bytes.then(give) : give(bytes);
      }
      case T.write: {
        const {node} = held(r.u32()), at = r.u64(), count = r.u32();
        writable();
        const store = () => {
          node.write(at, r.bytes.subarray(r.at, r.at + count));
          tree.touch(node);
          w.u32(count);
        };
        const here = node.contents();
        return here instanceof Promise ? here.then(store) : store();
      }
      case T.clunk: fids.delete(r.u32()); return;
      case T.fsync: held(r.u32()); return;
      // The guest's kernel settles locks between its own processes.
      case T.lock: held(r.u32()); w.u8(0); return;
      case T.getlock: {
        held(r.u32());
        r.at++;
        const start = r.u64(), length = r.u64(), process = r.u32(), UNLOCKED = 2;
        w.u8(UNLOCKED).u64(start).u64(length).u32(process).text(r.text());
        return;
      }
      case T.link: {
        const dir = dirOf(held(r.u32())), {node} = held(r.u32());
        writable();
        tree.link(dir, r.text(), node);
        return;
      }
      case T.rename: {
        const fid = held(r.u32()), to = dirOf(held(r.u32())), as = r.text();
        writable();
        if (!fid.dir) throw new TreeError(ERROR.invalid);
        tree.move(fid.dir, fid.name, to, as);
        Object.assign(fid, {dir: to, name: as});
        return;
      }
      case T.renameat: {
        const from = dirOf(held(r.u32())), name = r.text(), to = dirOf(held(r.u32()));
        writable();
        tree.move(from, name, to, r.text());
        return;
      }
      case T.unlinkat: {
        const dir = dirOf(held(r.u32())), name = r.text(), DIRECTORY = 0x200;
        writable();
        tree.remove(dir, name, !!(r.u32() & DIRECTORY));
        return;
      }
      case T.remove: {
        const id = r.u32(), fid = held(id);
        fids.delete(id);
        writable();
        if (!fid.dir) throw new TreeError(ERROR.invalid);
        tree.remove(fid.dir, fid.name, !!fid.node.children);
        return;
      }
      default: throw new TreeError(ERROR.unsupported);
    }
  }
  function request({bytes, reply: answer}: DeviceRequest) {
    if (bytes.length < 7) { answer(); return; }
    const r = new Reader(bytes), type = bytes[4]!, id = r.view.getUint16(5, true), w = new Writer();
    const done = () => { answer(w.finish(type + 1, id)); };
    const refuse = (error: unknown) => {
      const code = error instanceof TreeError ? error.code : ERROR.io;
      answer(new Writer().u32(code).finish(T.error, id));
    };
    let work: void | Promise<void>;
    try { work = reply(type, r, w); } catch (error) { refuse(error); return; }
    if (work instanceof Promise) work.then(done).catch(refuse);
    else done();
  }
  const pathOf = (node: TreeNode): string => {
    const names: string[] = [];
    for (let at: TreeNode | null = node; at?.parent; at = at.parent)
      for (const [name, child] of at.parent.children!) if (child === at) { names.unshift(name); break; }
    return '/' + names.join('/');
  };
  return {
    kind: 'files', features: 1, queues: [128], config, request,
    handles: () => [...fids].map(([id, {node, dir, name}]) => [id, dir && !node.children ? pathOf(dir).replace(/\/?$/, '/') + name : pathOf(node)]),
    restore(handles) {
      fids.clear();
      for (const [id, path] of handles) {
        const node = tree.find(path), at = path.lastIndexOf('/');
        if (!node) throw new Error('a file the saved machine holds is missing: ' + path);
        fids.set(id, {node, dir: path === '/' ? null : tree.find(path.slice(0, at) || '/')!, name: path.slice(at + 1), listing: null});
      }
    },
  };
}
