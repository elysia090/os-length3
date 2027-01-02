// One distribution root as content-addressed layers for any static host. This is a
// delivery form of the same tree, not a separate product or package selection.
// node ricebox/distribution/build/distribution.ts ROOT OUT [--name NAME] [--compiler FILE] [--decoder FILE] [--kernel FILE] [--init FILE] [--muk FILE]
// The root's filename binds its version and digest. Each pack is checked by its
// digest; a file is fetched when it is first read. The machine the root runs in
// is made from this tree, but for the parts given.
import {createHash} from 'node:crypto';
import {existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync} from 'node:fs';
import {basename, join} from 'node:path';
import {withCompression} from './compression-pool.ts';
import {packOf} from '../format/pack.ts';
import {PARTS, readMachine, WARM} from '../format/machine.ts';
import {buildMachine, putBlob} from './machine.ts';
import {readTarball} from '../host/node/tar.ts';
import {sha256} from '../host/node/hash.ts';
import type {Index} from '../format/manifest.ts';

const args = process.argv.slice(2);
/** The value given after `name`, taken out of the arguments. */
function flag(name: string): string | undefined {
  const i = args.indexOf(name);
  if (i < 0) return undefined;
  const v = args[i + 1];
  if (!v || v.startsWith('--')) throw new Error(`${name} requires a value`);
  args.splice(i, 2);
  return v;
}
const distributionName = flag('--name');
const parts = Object.fromEntries(PARTS.flatMap(name => { const file = flag(`--${name}`); return file ? [[name, file]] : []; }));
const [rootFile, out] = args;
if (args.length !== 2 || !rootFile || !out || args.some(arg => arg.startsWith('--'))) {
  console.error(`usage: distribution.ts ROOT OUT [--name NAME]${PARTS.map(name => ` [--${name} FILE]`).join('')}`);
  process.exit(2);
}
// Before the root is read: what cannot be made stops it at once.
const machineBytes = buildMachine(parts);

// A root is a few hundred megabytes: past a few gigabytes held, something is wrong, and it stops before the machine does.
setInterval(() => { const rss = process.memoryUsage().rss; if (rss > 3e9) { console.error(`distribution.ts: holding ${(rss / 1e9).toFixed(1)} GB; stopped`); process.exit(1); } }, 500).unref();

const named = /^[a-zA-Z0-9._-]+-(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)-x86_64-([0-9a-f]{64})\.tar\.zst$/.exec(basename(rootFile));
if (!named) throw new Error(`${basename(rootFile)} is not named as a release root (NAME-X.Y.Z-x86_64-<sha256>.tar.zst)`);
const [, version = '', rootSha = ''] = named;
const got = sha256(readFileSync(rootFile));
if (got !== rootSha) throw new Error(`${basename(rootFile)}: its bytes are sha256 ${got}, not the digest in its name`);

// Which package owns each file: P: names one, F: a directory, R: a file in the last F (read in a first pass: the db comes after most files).
const owner = new Map<string, string>();
const LOCAL = 'local';
let osRelease = '';
await readTarball(rootFile, (e, bytes) => {
  if (!bytes) return;
  if (e.path === '/usr/lib/apk/db/installed') {
    let pkg = '', dir = '';
    for (const line of bytes.toString('utf8').split('\n')) {
      if (line.startsWith('P:')) pkg = line.slice(2);
      else if (line.startsWith('F:')) dir = line.slice(2);
      else if (line.startsWith('R:')) owner.set(`/${dir ? `${dir}/` : ''}${line.slice(2)}`, pkg);
      else if (line === '') { pkg = ''; dir = ''; }
    }
  }
  if (e.path === '/etc/os-release') osRelease = bytes.toString('utf8');
});
const release: Record<string, string> = Object.fromEntries(osRelease.split('\n').flatMap((l) => {
  const m = /^([A-Z_]+)="?([^"]*)"?$/.exec(l);
  return m ? [[m[1], m[2]]] : [];
}));
if (release.VERSION_ID !== version) throw new Error(`${basename(rootFile)}: its /etc/os-release says ${release.VERSION_ID}, its name ${version}`);

// Second pass: the archive waits when all compression slots or their byte
// budget are occupied.
/** A file's bytes as its pack keeps them: compressed when that is smaller, else raw. */
type Stored = {bytes: Buffer; raw: boolean};
const {entries,manifest,packed}=await withCompression(async compress=>{
  const packed = new Map<string, Stored>();
  const {entries,manifest}=await readTarball(rootFile,(e,bytes)=>{
    if (!bytes) return;
    const {path} = e;
    const stored: Stored = {bytes, raw: true};
    packed.set(path, stored); // Archive order, not compression completion order.
    if (bytes.length) return compress(bytes, (bytes, raw) => { stored.bytes = bytes; stored.raw = raw; }, true);
  });
  return {entries,manifest,packed};
});
/** Where a file is: its package's pack, its line in the pack's table (-1: empty, stored nowhere), its stored length. */
interface Place { who: string; entry: number; len: number; raw: boolean }
const packs = new Map<string, Buffer[]>();
const places = new Map<string, Place>();
const placed: {e: (typeof entries)[number]; place: Place}[] = [];
for (const e of entries.filter((x) => x.type === 'file')) {
  const place = places.get(e.same ?? e.path) ?? (() => {
    const who = owner.get(e.path) ?? LOCAL;
    const s = packed.get(e.path);
    if (!s) throw new Error(`${e.path}: read once, not twice`);
    const {bytes, raw} = s;
    let pack = packs.get(who);
    if (!pack) { pack = []; packs.set(who, pack); }
    // An empty file stores nothing, and has no line of its pack's table.
    const pl: Place = {who, entry: bytes.length ? pack.push(bytes) - 1 : -1, len: bytes.length, raw};
    places.set(e.path, pl);
    return pl;
  })();
  placed.push({e, place});
}
packed.clear();

mkdirSync(join(out, 'packs'), {recursive: true});
mkdirSync(join(out, 'blobs'), {recursive: true});
const order = [...packs.keys()].sort();
const ats = new Map<string, number[]>();
const packList = order.map((who) => {
  const made = packOf(packs.get(who) ?? [], (b) => createHash('sha256').update(b).digest());
  const file = join(out, 'packs', made.name);
  if (!existsSync(file)) writeFileSync(file, made.bytes);
  ats.set(who, made.at);
  return {name: made.name, owner: who, bytes: made.bytes.length};
});
const number = new Map(order.map((who, k) => [who, k]));
const files: Index['files'] = placed.map(({e, place: {who, entry, len, raw}}) => ({
  path: e.path, mode: e.mode, size: e.size ?? 0, pack: number.get(who) ?? 0, at: entry < 0 ? 0 : ats.get(who)?.[entry] ?? 0, len, ...(raw ? {raw: true} : {}),
}));

const machine = readMachine(Object.fromEntries(PARTS.map(name => [name, putBlob(out, machineBytes[name])])));
const index: Index = {
  name: release.NAME ?? 'ricebox', version, sha256: rootSha, codec: 'zstd',
  packs: packList,
  dirs: entries.filter((e) => e.type === 'dir').map((e) => ({path: e.path, mode: e.mode})),
  links: entries.filter((e) => e.type === 'link').map((e) => ({path: e.path, target: e.target ?? ''})),
  files, machine,
};
const json = Buffer.from(JSON.stringify(index));
const indexSha = sha256(json);
const indexPath = `index-${indexSha}.json`;
writeFileSync(join(out, indexPath), json);
const profile = /^base\.profile=(.*)$/m.exec(manifest ?? '')?.[1] ?? '';
const about = {
  name: distributionName || index.name, version, sha256: rootSha, bytes: statSync(rootFile).size, file: basename(rootFile),
  root: {name: index.name, profile},
  index: {path: indexPath, sha256: indexSha, size: json.length},
};
writeFileSync(join(out, 'webroot.json'), `${JSON.stringify(about, null, 2)}\n`);

// Artifacts a previous distribution left here, and this one does not name, go (only names this script makes), and
// the machine saved with it (../deployment/warm.ts).
rmSync(join(out, WARM), {force: true});
const keep = new Set([indexPath, 'webroot.json', ...packList.map((p) => `packs/${p.name}`), ...PARTS.map(name => machine[name].path)]);
for (const f of readdirSync(out)) if (/^index-[0-9a-f]{64}\.json$/.test(f) && !keep.has(f)) rmSync(join(out, f));
for (const [dir, re] of [['packs', /^[0-9a-f]{64}\.pack$/], ['blobs', /^[0-9a-f]{64}\.bin$/]] as const) {
  for (const f of readdirSync(join(out, dir))) if (re.test(f) && !keep.has(`${dir}/${f}`)) rmSync(join(out, dir, f));
}
const total = packList.reduce((n, p) => n + p.bytes, 0);
console.log(`${about.name} ${version} (root sha256 ${rootSha.slice(0, 12)}…): ${packList.length} packs ${total} bytes, ${files.length} files, ${index.dirs.length} dirs, ${index.links.length} links; the machine ${PARTS.reduce((n, name) => n + machine[name].size, 0)} bytes; index ${indexPath} ${json.length} bytes`);

