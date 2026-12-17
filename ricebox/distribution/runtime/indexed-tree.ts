// One generation's authenticated, demand-materialized namespace. This reads
// no whole archive index, pack digest table, or dormant inode at startup.
import {Vfs, mountTarget, indexedMount, captureExecutableSource, type File} from '../../tslinux/files.ts';
import {epoch, rangeNow} from '../../host/platform.ts';
import {NamespaceIndex, pagePath, type PublishedNamespace, type DirRow, type FileRow, type Row} from '../format/namespace.ts';
import type {ExecutableArtifact} from '../format/manifest.ts';
import {publishedSeedBytes, type PublishedSeed} from './published-seed.ts';

const hex = (m: Uint8Array) => Array.from(m, b => b.toString(16).padStart(2, '0')).join('');
function nameRow(row: Row): Exclude<Row, {kind:'h'}> {
  if (row.kind === 'h') throw new Error('Fingerprint metadata cannot name a VFS entry');
  return row;
}
interface ArchiveTools {
  /** Synchronously inspect the supplied view without keeping or mutating it. */
  sha256(bytes: Uint8Array): Uint8Array<ArrayBuffer>;
  unzstd(bytes: Uint8Array, size: number): Uint8Array<ArrayBuffer>;
}

export function indexedTree(root: PublishedNamespace, maker: Uint8Array, base: string,
    tools: ArchiveTools, signal: AbortSignal,
    input?: typeof rangeNow, seed?: PublishedSeed) {
  // The built-in XHR gives us its buffer. Any supplied reader lends a view.
  const ownsRangeBytes = input === undefined, read = ownsRangeBytes ? rangeNow : input;
  const once = new Set<string>();
  function checked(path: string, at: number, len: number, whole: number, digest: string): Uint8Array<ArrayBuffer> {
    signal.throwIfAborted();
    const {status, bytes} = read(new URL(path, base).href, at, len);
    let view: Uint8Array<ArrayBuffer>;
    if (status === 206 && bytes.byteLength === len) view = bytes;
    else if (status === 200 && bytes.byteLength === whole && at <= whole && len <= whole - at) view = bytes.subarray(at, at + len);
    else throw new Error('Wrong published namespace body or extent: ' + path);
    if (view.byteLength !== len || hex(tools.sha256(view)) !== digest) throw new Error('Wrong published namespace digest: ' + path);
    signal.throwIfAborted();
    return view;
  }
  const index = new NamespaceIndex(ref => {
    const path = pagePath(ref);
    if (once.has(path)) throw new Error('Reentrant published namespace acquisition');
    once.add(path);
    try {
      // Only a whole extent can use a seed. A validated PackedMember starts
      // after its nonempty digest table (namespace.ts: at >= 32 * count > 0),
      // even if its bytes happen to match a bootstrap page.
      return (seed && publishedSeedBytes(seed, signal, ref)) ?? checked(path, 0, ref.size, ref.size, ref.sha256);
    }
    finally { once.delete(path); }
  });
  const known = new Map<string, {program: ExecutableArtifact}>();
  // Indexed directory entries already retain their singleton inode. Only
  // true hardlinks need identity across separately materialized names.
  let links: Map<string, {file: File; row: FileRow}> | undefined;
  const mounted = epoch();
  let materialized = 0;
  function checkedNode(row: Row) {
    materialized++;
    const entry = nameRow(row);
    switch (entry.kind) {
      case 'd': return directory(entry);
      case 'l': return indexedMount.link(entry.target, mounted);
      case 'f': {
        const origin = entry.slot === undefined ? entry.origin : entry.origin + ':' + entry.slot;
        const prior = entry.nlink > 1 ? links?.get(origin) : undefined;
        if (prior) {
          if (prior.row.size !== entry.size || prior.row.mode !== entry.mode || prior.row.nlink !== entry.nlink ||
              prior.row.member?.sha256 !== entry.member?.sha256 ||
              prior.row.executable?.wasm.sha256 !== entry.executable?.wasm.sha256) throw new Error('Contradictory canonical inode');
          return prior.file;
        }
        const file = indexedMount.file(entry.slot === undefined ? entry : {...entry, origin}, mounted, () => {
          if (!entry.member) return new Uint8Array(0);
          const {pack, at, len, packBytes, sha256, raw} = entry.member;
          const stored = checked('packs/' + pack, at, len, packBytes, sha256);
          // Adopt an exact, owned response only, never a view into a whole pack.
          const bytes = !raw ? tools.unzstd(stored, entry.size)
            : ownsRangeBytes && stored.byteOffset === 0 && stored.byteLength === stored.buffer.byteLength
              ? stored : Uint8Array.from(stored);
          if (bytes.byteLength !== entry.size) throw new Error('Wrong published payload length');
          return bytes;
        });
        if (entry.nlink > 1) (links ??= new Map()).set(origin, {file, row: entry});
        if (entry.executable) known.set(entry.origin, {program: entry.executable});
        return file;
      }
    }
  }
  function directory(entry: DirRow): Vfs['root'] {
    const {page} = entry;
    return indexedMount.directory(entry, mounted, {
      size: entry.count,
      find(name) {
        const row = index.find(page, name);
        return row ? checkedNode(row) : undefined;
      },
      *names(after) {
        for (const row of index.rows(page, after)) yield nameRow(row).name;
      },
    });
  }
  const vfs = new Vfs(directory(root.tree));
  // Kernel devices are real and are not fetched from the archive. A pack's
  // empty /dev placeholder supplies mode as it did when the eager mount ran.
  const slot = index.find(root.tree.page, 'dev');
  if (slot) {
    if (slot.kind !== 'd' || slot.count !== 0) throw new Error('Published /dev must be an empty mountpoint');
    vfs.devices.root.mode = (vfs.devices.root.mode & ~0o7777) | slot.mode;
  }
  const origin = 'maker:' + root.maker.sha256, path = '/run/box/muk';
  mountTarget(vfs).file(path, 0o755, maker.byteLength, () => maker, origin);
  const source = captureExecutableSource(vfs, path, {origin, size: maker.byteLength});
  const fingerprints = (size: number): readonly string[] | undefined => {
    const result = index.find(root.fingerprints, String(size));
    if (!result) return;
    if (result.kind !== 'h') throw new Error('A namespace row cannot certify generated code');
    return result.digests;
  };
  return {vfs, source, origin, known, fingerprints, materialized: () => materialized, retainedLinkGroups: () => links?.size ?? 0};
}
