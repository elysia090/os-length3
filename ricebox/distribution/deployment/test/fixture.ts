import type {TestContext} from 'node:test';
import {mkdtempSync,mkdirSync,writeFileSync,rmSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {createHash} from 'node:crypto';
import {gzipSync} from 'node:zlib';
import {PARTS, type MachineAssets} from '../../format/machine.ts';
import {packOf} from '../../format/pack.ts';

export function fixture(t: TestContext) {
  const root = mkdtempSync(join(tmpdir(), 'ricebox-assets-'));
  t.after(() => rmSync(root, {recursive: true, force: true}));
  mkdirSync(join(root, 'blobs')); mkdirSync(join(root, 'packs'));
  const hash = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');
  const blob = (text: string) => { const bytes = gzipSync(text), sha256 = hash(bytes); const path = `blobs/${sha256}.bin`; writeFileSync(join(root, path), bytes); return {path, sha256, size: bytes.length, bytes: text.length}; };;
  const machine = Object.fromEntries(PARTS.map(name => [name, blob(name)])) as unknown as MachineAssets;
  const pack = packOf([Buffer.from('file contents')], b => createHash('sha256').update(b).digest());
  writeFileSync(join(root, 'packs', pack.name), pack.bytes);
  const index = {sha256: 'root', version: '0.0.1',codec:'zstd',dirs:[],links:[], machine, packs: [{name:pack.name,bytes:pack.bytes.length}], files: [{path:"/file",mode:0o644,size:13,raw:true,pack:0,at:pack.at[0],len:13}]};
  const bytes = Buffer.from(JSON.stringify(index)), sha256 = hash(bytes), path = `index-${sha256}.json`;
  writeFileSync(join(root, path), bytes);
  writeFileSync(join(root, 'webroot.json'), JSON.stringify({sha256:'root', version:'0.0.1', index: {path, sha256, size:bytes.length}}));
  writeFileSync(join(root, '.env'), 'must never be deployed');
  return {root, machine, pack};
}

