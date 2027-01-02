import {test} from 'node:test';
import assert from 'node:assert/strict';
import {writeFileSync,readFileSync,rmSync,symlinkSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {distributionAssets} from '../assets.ts';
import {warmOf} from '../../format/machine.ts';
import {fixture} from './fixture.ts';

test('connects only manifest-listed assets, no secrets or product paths', t => {
  const {root} = fixture(t), files = distributionAssets(root);
  assert.equal(files.size, 8);
  assert.ok([...files.keys()].every(p => p.startsWith('ricebox/')));
  assert.ok(![...files.keys()].some(p => /why|\.env/.test(p)));
});
test('rejects a changed part of the machine before emission', t => {
  const {root, machine: {compiler}} = fixture(t), bytes = readFileSync(join(root, compiler.path));
  bytes[bytes.length - 1]! ^= 1;
  writeFileSync(join(root, compiler.path), bytes);
  assert.throws(() => distributionAssets(root), /wrong digest/);
});
test('fails before deployment when asset limit is exceeded', t => {
  const {root} = fixture(t);
  assert.throws(() => distributionAssets(root, {maxAssetBytes: 1}), /deployment asset limit/);
});
test('a root without a machine needs one beside it', t => {
  const {root, machine} = fixture(t), about = JSON.parse(readFileSync(join(root, 'webroot.json'), 'utf8'));
  const {machine: _, ...index} = JSON.parse(readFileSync(join(root, about.index.path), 'utf8'));
  const bytes = Buffer.from(JSON.stringify(index)), sha256 = createHash('sha256').update(bytes).digest('hex'), path = `index-${sha256}.json`;
  writeFileSync(join(root, path), bytes);
  writeFileSync(join(root, 'webroot.json'), JSON.stringify({...about, index: {path, sha256, size: bytes.length}}));
  assert.throws(() => distributionAssets(root), /no machine/);
  writeFileSync(join(root, 'machine.json'), JSON.stringify(machine));
  assert.ok(distributionAssets(root).has('ricebox/machine.json'));
  rmSync(join(root, machine.muk.path));
  assert.throws(() => distributionAssets(root), /ENOENT/);
});
test('a saved machine goes with its root, and only with the machine it is of', t => {
  const {root, machine} = fixture(t), write = (of: string[]) => writeFileSync(join(root, 'warm.json'), JSON.stringify({of, state: machine.kernel, code: machine.muk, handles: [[1, '/']]}));
  write(warmOf(machine));
  assert.ok(distributionAssets(root).has('ricebox/warm.json'));
  write(['another']);
  assert.throws(() => distributionAssets(root), /of another one/);
});
test('refuses symbolic links and path escape declarations', t => {
  const {root, machine: {compiler}} = fixture(t);
  const bytes = readFileSync(join(root, compiler.path));
  rmSync(join(root, compiler.path)); writeFileSync(join(root,'outside'),bytes);
  symlinkSync('../outside', join(root, compiler.path));
  assert.throws(() => distributionAssets(root), /symbolic link/);
  assert.throws(() => distributionAssets(root, {base:'../oops'}), /relative asset directory/);
});
test('rejects a pack with changed bytes using the shared pack verifier', t => {
  const {root, pack} = fixture(t);
  pack.bytes[pack.bytes.length - 1] ^= 1;
  writeFileSync(join(root,'packs',pack.name),pack.bytes);
  assert.throws(() => distributionAssets(root), /not the file its table names/);
});

test('staging rejects both retired file owners and mixed names instead of silently falling back', t => {
  const {root}=fixture(t),about=JSON.parse(readFileSync(join(root,'webroot.json'),'utf8'));
  const original=JSON.parse(readFileSync(join(root,about.index.path),'utf8'));
  for(const selection of [{fileCore:null},{fileCore:false},{fileCore:{}},{fileStore:null},{fileStore:false},{fileStore:{}},{fileCore:{},fileStore:{}}]) {
    const bytes=Buffer.from(JSON.stringify({...original,...selection})),sha256=createHash('sha256').update(bytes).digest('hex'),path=`index-${sha256}.json`;
    writeFileSync(join(root,path),bytes);writeFileSync(join(root,'webroot.json'),JSON.stringify({...about,index:{path,sha256,size:bytes.length}}));
    assert.throws(()=>distributionAssets(root),/Unsupported file owner/);
  }
});
