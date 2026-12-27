import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {LINE, packOf} from '../../../format/pack.ts';
import type {Packed} from '../../../format/mount.ts';
import {packReader, type Ranged} from '../pack-reader.ts';

const hash = (bytes: Uint8Array) => new Uint8Array(createHash('sha256').update(bytes).digest());
const digest = async (bytes: Uint8Array) => hash(bytes);
const small = [new TextEncoder().encode('one'), new TextEncoder().encode('another')];
const large = [new Uint8Array(200_000).fill(1), new Uint8Array(90_000).fill(2)];

function packed(files: Uint8Array[]) {
  const pack = packOf(files, hash);
  const index: Packed = {codec: 'zstd', packs: [{name: pack.name, bytes: pack.bytes.length}], dirs: [], links: [],
    files: files.map((bytes, i) => ({path: `/${i}`, mode: 0o644, size: bytes.length, pack: 0, at: pack.at[i]!, len: bytes.length, raw: true}))};
  return {pack, index};
}
function reader(files: Uint8Array[], answer?: (at: number, length: number, bytes: Uint8Array) => Ranged) {
  const {pack, index} = packed(files), asked: [number, number][] = [];
  const read = packReader(index, 'https://root.example/', {digest, decode() { throw new Error('a raw file was decoded'); },
    again: [0, 0], async range(url, at, length) {
      assert.equal(url, `https://root.example/packs/${pack.name}`);
      asked.push([at, length]);
      return answer?.(at, length, pack.bytes) ?? {status: 206, bytes: pack.bytes.slice(at, at + length)};
    }});
  return {pack, index, read, asked};
}

test('a small pack comes whole, once, for all of its files', async () => {
  const {pack, index, read, asked} = reader(small);
  assert.deepEqual(await Promise.all(index.files.map(read)), small);
  assert.deepEqual(asked, [[0, pack.bytes.length]]);
});

test('a large pack gives its table once and each file by itself', async () => {
  const {index, read, asked} = reader(large);
  assert.deepEqual(await Promise.all(index.files.map(read)), large);
  const of = ({at, len}: {at: number; len: number}) => [at, len];
  assert.deepEqual(asked.sort((a, b) => a[0] - b[0]), [[0, 2 * LINE], ...index.files.map(of)].sort((a, b) => a[0]! - b[0]!));
});

test('a server that ignores ranges answers the same', async () => {
  for (const files of [small, large]) {
    const {index, read} = reader(files, (_at, _length, bytes) => ({status: 200, bytes}));
    assert.deepEqual(await Promise.all(index.files.map(read)), files);
  }
});

test('an empty file asks for nothing', async () => {
  const {index, read, asked} = reader(small);
  assert.deepEqual(await read({...index.files[0]!, len: 0, size: 0}), new Uint8Array(0));
  assert.deepEqual(asked, []);
});

test('bytes that are not what the pack names are refused, table and file each', async () => {
  for (const [offset, error] of [[0, /table/], [2 * LINE, /file/]] as const) {
    const {index, read} = reader(large, (at, length, bytes) => {
      const wrong = bytes.slice();
      wrong[offset]! ^= 1;
      return {status: 206, bytes: wrong.slice(at, at + length)};
    });
    await assert.rejects(read(index.files[0]!), error);
  }
  await assert.rejects((async () => { const {read, index} = reader(small, () => ({status: 206, bytes: new Uint8Array(1)})); await read(index.files[0]!); })(), /length/);
  await assert.rejects((async () => { const {read, index} = reader(small); await read({...index.files[0]!, at: 1}); })(), /outside its pack/);
});

test('a failed read is asked again, not remembered', async () => {
  let down = true;
  const {index, read} = reader(small, (at, length, bytes) => down ? {status: 503, bytes: new Uint8Array(0)} : {status: 206, bytes: bytes.slice(at, at + length)});
  await assert.rejects(read(index.files[0]!), /answered 503/);
  down = false;
  assert.deepEqual(await read(index.files[0]!), small[0]);
});

test('a read that fails on its way is asked again; an answer that says no is not', async () => {
  for (const failure of ['throws', 503, 'cut'] as const) {
    let failures = 2;
    const {index, read} = reader(large, (at, length, bytes) => {
      if (failures-- > 0) {
        if (failure === 'throws') throw new TypeError('network');
        return failure === 'cut' ? {status: 206, bytes: bytes.slice(at, at + length - 1)} : {status: failure, bytes: new Uint8Array(0)};
      }
      return {status: 206, bytes: bytes.slice(at, at + length)};
    });
    assert.deepEqual(await read(index.files[0]!), large[0]);
  }
  const {index, read, asked} = reader(large, () => ({status: 404, bytes: new Uint8Array(0)}));
  await assert.rejects(read(index.files[0]!), /404/);
  assert.equal(asked.length, 2, 'the table and the file, once each');
});
