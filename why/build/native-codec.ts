// The packaged native CLI reuses the Zstandard library already made for
// the same x86-64 musl Ricebox root. This is a build input, not another root
// or a runtime search path.
import {createHash} from 'node:crypto';
import {mkdirSync, readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {zstdDecompressSync} from 'node:zlib';
import {checkedRange, type Packed} from '../../ricebox/distribution/format/pack.ts';

const library = '/usr/lib/libzstd.a';
const size = 860372;
// Zstandard 1.5.7, built by ricebox/distribution/packages/zstd/recipe.sh
// for x86-64 musl. Upstream source SHA: ricebox/distribution/pins/sources.env.
const archiveSha = '7653e6e4717467ca018c2efe6a818389edf9d2e0a36df4f734f5d831046289cd';
const sha = (b: Uint8Array) => createHash('sha256').update(b).digest();
interface Index extends Packed {
  codec: string;
  files: Array<Packed['files'][number] & {path: string; size: number; raw?: boolean}>;
}

/** Use only the index snapshot the caller has already pinned. */
export function stageNativeCodec(indexBytes: Uint8Array, packs: string, dest: string): void {
  const index = JSON.parse(Buffer.from(indexBytes).toString('utf8')) as Index;
  const [entry, duplicate] = index.files.filter(f => f.path === library);
  const pack = entry && index.packs[entry.pack];
  if (index.codec !== 'zstd' || !entry || duplicate || entry.size !== size || !entry.len ||
      !pack || !/^[a-f0-9]{64}\.pack$/.test(pack.name) || pack.bytes > 128*2**20) {
    throw new Error('WHY native codec: missing or unrecognized packaged Zstandard');
  }
  // The parent builder only extracts plain files under its private stage.
  const data = readFileSync(join(packs, pack.name));
  if (data.length !== pack.bytes) throw new Error('WHY native codec: wrong pack size');
  const read = checkedRange(index, (name, at, len) => {
    if (name !== pack.name || !Number.isSafeInteger(at) || !Number.isSafeInteger(len) ||
        at < 0 || len < 0 || len > data.length - at) {
      throw new Error('WHY native codec: invalid pack range');
    }
    return data.subarray(at, at + len);
  }, sha);
  const stored = read(entry.pack, entry.at, entry.len);
  const decoded = entry.raw ? Buffer.from(stored) : zstdDecompressSync(stored, {maxOutputLength: size});
  if (decoded.length !== size || sha(decoded).toString('hex') !== archiveSha) {
    throw new Error('WHY native codec: wrong static archive pin');
  }
  mkdirSync(dest, {mode: 0o700});
  writeFileSync(join(dest, 'libzstd.a'), decoded, {flag: 'wx'});
}
