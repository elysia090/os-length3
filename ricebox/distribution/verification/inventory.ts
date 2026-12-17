// Native and prepared-distribution inventories for release parity verification.
import {lstatSync, readFileSync, readdirSync, readlinkSync, statSync} from 'node:fs';
import {join} from 'node:path';
import {byPath, type Entry, type Tree} from '../format/inventory.ts';
import {webExecutableSources} from '../format/executable-source.ts';
import {sha256} from '../host/node/hash.ts';
import {readTarball} from '../host/node/tar.ts';
import {openDistribution} from '../deployment/local.ts';

/** An installed root, walked as the host has it. */
function readDir(root: string): Tree {
  const entries: Entry[] = [];
  (function walk(dir: string, rel: string) {
    for (const name of readdirSync(dir).sort()) {
      const full = join(dir, name), path = `${rel}/${name}`, st = lstatSync(full);
      if (st.isSymbolicLink()) entries.push({path, type: 'link', mode: 0o777, target: readlinkSync(full)});
      else if (st.isDirectory()) { entries.push({path, type: 'dir', mode: st.mode & 0o7777}); walk(full, path); }
      else if (st.isFile()) entries.push({path, type: 'file', mode: st.mode & 0o7777, size: st.size, sha256: sha256(readFileSync(full))});
      else entries.push({path, type: 'other', mode: st.mode & 0o7777});
    }
  })(root, '');
  entries.sort(byPath);
  return {entries};
}

export async function nativeTree(at: string): Promise<Tree> {
  return statSync(at).isDirectory() ? readDir(at) : readTarball(at);
}

/** Every path of the web root, each file's bytes decoded from its pack and hashed; and each pack checked whole. */
export function webTree(dir: string): Tree {
  const web = openDistribution(dir);
  const {index} = web;
  try {
    web.checkAll();
    const entries: Entry[] = [
      ...index.dirs.map((d): Entry => ({path: d.path, type: 'dir', mode: d.mode})),
      ...index.links.map((l): Entry => ({path: l.path, type: 'link', mode: 0o777, target: l.target})),
      ...index.files.map((f): Entry => {
        const bytes = web.read(f);
        if (bytes.length !== f.size) throw new Error(`${f.path}: ${bytes.length} bytes from its pack, its index says ${f.size}`);
        return {path: f.path, type: 'file', mode: f.mode, size: f.size, sha256: sha256(bytes)};
      }),
    ];
    entries.sort(byPath);
    const programs = webExecutableSources(index);
    const at = new Map<string, Entry>(), ambiguous = new Set<string>();
    for (const entry of entries) {
      if (programs.size && at.has(entry.path)) ambiguous.add(entry.path);
      at.set(entry.path, entry);
    }
    // The source named by a published program is the executable in the
    // native-parity inventory. The prepared image is a separate artifact.
    for (const {source} of programs.values()) {
      const entry = at.get(source.path);
      if (entry?.type !== 'file' || ambiguous.has(source.path)) {
        throw new Error(source.path + ': published executable source is not an unambiguous regular file');
      }
      if (!Number.isSafeInteger(entry.mode) || entry.mode < 0 || entry.mode > 0o7777 || !(entry.mode & 0o111)) {
        throw new Error(source.path + ': published executable source must have a valid executable mode');
      }
      if (entry.size !== source.size || entry.sha256 !== source.sha256) {
        throw new Error(source.path + ': published executable source has ' + entry.size + ' bytes and sha256 ' + entry.sha256 +
          ' in the packed root; expected ' + source.size + ' bytes and sha256 ' + source.sha256);
      }
    }
    // Legacy hot programs instead carry a separate copy of their source bytes.
    for (const t of index.translations ?? []) {
      const elf = sha256(web.blob(t.elf));
      web.blob(t.wasm);
      if (elf !== t.sha256 || at.get(t.path)?.sha256 !== elf) throw new Error(`${t.elf.path}: sha256 ${elf}, not ${t.path} of the root (${at.get(t.path)?.sha256 ?? 'none'})`);
    }
    return {entries, about: web.about, index};
  } finally { web.close(); }
}

