// The host's half of each device, driven as a driver would, without a machine.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {FileTree, virtioChannels, virtioDisk, virtioFiles, type Device} from '../../src/sdk/index.ts';

const encoder = new TextEncoder(), decoder = new TextDecoder();
const ask = (device: Device, queue: number, bytes: Uint8Array, room: number) => new Promise<Uint8Array>(resolve =>
  device.request({queue, bytes: bytes.slice(), room, reply(answer = new Uint8Array()) { resolve(answer.slice()); return true; }}));

/** 9P2000.L words: numbers by width, strings with their length. */
function pack(type: number, ...fields: (string | [bits: number, value: number | bigint] | Uint8Array)[]) {
  const out: number[] = [0, 0, 0, 0, type, 7, 0];
  const word = (bits: number, value: bigint) => { for (let i = 0; i < bits; i += 8) out.push(Number(value >> BigInt(i) & 255n)); };
  for (const f of fields) {
    if (typeof f === 'string') { const b = encoder.encode(f); word(16, BigInt(b.length)); out.push(...b); }
    else if (f instanceof Uint8Array) out.push(...f);
    else word(f[0], BigInt(f[1]));
  }
  new DataView(Uint8Array.from(out).buffer);
  const bytes = Uint8Array.from(out);
  new DataView(bytes.buffer).setUint32(0, bytes.length, true);
  return bytes;
}
const u8 = (v: number): [number, number] => [8, v], u16 = (v: number): [number, number] => [16, v];
const u32 = (v: number): [number, number] => [32, v], u64 = (v: number): [number, number] => [64, v];

function client(tree: FileTree, readOnly = false) {
  const device = virtioFiles({name: 'host', tree, readOnly});
  return {device, async call(type: number, ...fields: Parameters<typeof pack> extends [number, ...infer F] ? F : never) {
    const answer = await ask(device, 0, pack(type, ...fields), 1 << 20), view = new DataView(answer.buffer);
    assert.equal(view.getUint32(0, true), answer.length);
    if (answer[4] === 7) throw Object.assign(new Error('refused'), {code: view.getUint32(7, true)});
    assert.equal(answer[4], type + 1);
    return answer.subarray(7);
  }};
}
const refused = (code: number) => (e: unknown) => (e as {code?: number}).code === code;

test('a file tree is walked, read and written through its file server', async () => {
  const tree = new FileTree(() => 5000);
  tree.put('/etc/name', encoder.encode('sods\n'));
  const {call} = client(tree);
  await call(100, u32(8192), '9P2000.L');
  await call(104, u32(0), u32(0xffffffff), 'root', '', u32(0));
  assert.equal(new DataView((await call(110, u32(0), u32(1), u16(2), 'etc', 'name')).slice().buffer).getUint16(0, true), 2);
  await assert.rejects(call(110, u32(0), u32(2), u16(1), 'absent'), refused(2));
  // A walk that fails part way says how far it came and makes no handle.
  assert.equal((await call(110, u32(0), u32(2), u16(2), 'etc', 'absent'))[0], 1);
  await assert.rejects(call(24, u32(2), u64(0x7ff)), refused(9));
  const read = await call(116, u32(1), u64(1), u32(100));
  assert.equal(decoder.decode(read.subarray(4)), 'ods\n');
  await call(110, u32(0), u32(3), u16(1), 'etc');
  await call(14, u32(3), 'new', u32(1), u32(0o600), u32(4));
  await call(118, u32(3), u64(2), u32(3), encoder.encode('abc'));
  assert.deepEqual(tree.find('/etc/new')!.contents(), Uint8Array.of(0, 0, 97, 98, 99));
  assert.equal(tree.find('/etc/new')!.gid, 4);
  await call(110, u32(0), u32(4), u16(1), 'etc');
  await call(74, u32(4), 'new', u32(0), 'moved');
  await assert.rejects(call(76, u32(0), 'etc', u32(0x200)), refused(39));
  await call(76, u32(0), 'moved', u32(0));
  assert.equal(tree.find('/moved'), undefined);
});

test('a read-only tree refuses every change', async () => {
  const tree = new FileTree();
  tree.put('/a', encoder.encode('a'));
  const {call} = client(tree, true), before = tree.changes;
  await call(104, u32(0), u32(0xffffffff), 'root', '', u32(0));
  await call(110, u32(0), u32(1), u16(1), 'a');
  for (const work of [
    () => call(12, u32(1), u32(1)), () => call(14, u32(0), 'b', u32(1), u32(0o600), u32(0)), () => call(72, u32(0), 'd', u32(0o700), u32(0)),
    () => call(16, u32(0), 'l', 'a', u32(0)), () => call(118, u32(1), u64(0), u32(1), encoder.encode('b')),
    () => call(76, u32(0), 'a', u32(0)), () => call(74, u32(0), 'a', u32(0), 'b'), () => call(70, u32(0), u32(1), 'b'),
    () => call(26, u32(1), u32(1), u32(0), u32(0), u32(0), u64(0), u64(0), u64(0), u64(0), u64(0)), () => call(122, u32(1)),
  ]) await assert.rejects(work(), refused(30));
  assert.equal(tree.changes, before);
});

test('contents are fetched once, when first read, and a failed fetch is an input error', async () => {
  const tree = new FileTree();
  let loads = 0, good = false;
  tree.put('/f', new Uint8Array()).lazy(3, async () => { loads++; if (!good) throw new Error('offline'); return encoder.encode('abc'); });
  const {call} = client(tree);
  await call(104, u32(0), u32(0xffffffff), 'root', '', u32(0));
  await call(110, u32(0), u32(1), u16(1), 'f');
  await call(24, u32(1), u64(0x7ff));
  assert.equal(loads, 0);
  await assert.rejects(call(116, u32(1), u64(0), u32(9)), refused(5));
  good = true;
  await Promise.all([call(116, u32(1), u64(0), u32(9)), call(116, u32(1), u64(1), u32(9))]);
  await call(116, u32(1), u64(0), u32(9));
  assert.equal(loads, 2);
});

test('handles are taken up by the server of a resumed machine', async () => {
  const make = () => { const tree = new FileTree(); tree.put('/d/f', encoder.encode('kept')); return tree; };
  const old = client(make());
  await old.call(104, u32(0), u32(0xffffffff), 'root', '', u32(0));
  await old.call(110, u32(0), u32(5), u16(2), 'd', 'f');
  await old.call(110, u32(0), u32(6), u16(1), 'd');
  const next = client(make());
  next.device.restore(old.device.handles());
  assert.equal(decoder.decode((await next.call(116, u32(5), u64(0), u32(9))).subarray(4)), 'kept');
  await next.call(110, u32(6), u32(7), u16(1), 'f');
  assert.throws(() => client(new FileTree()).device.restore(old.device.handles()), /missing/);
});

test('a disk serves requests in order and reports failures', async () => {
  const bytes = new Uint8Array(2048), log: string[] = [];
  const pause = () => new Promise<void>(resolve => setTimeout(resolve, 2));
  let broken = false;
  const disk = virtioDisk({bytes: 2048,
    async read(at, into) { await pause(); if (broken) throw new Error('gone'); log.push('read'); into.set(bytes.subarray(at, at + into.length)); },
    async write(at, from) { await pause(); log.push('write'); bytes.set(from, at); },
    flush() { log.push('flush'); }});
  const head = (type: number, sector: number, data = new Uint8Array()) => {
    const b = new Uint8Array(16 + data.length); b[0] = type; b[8] = sector; b.set(data, 16); return b;
  };
  const [wrote, flushed, read] = await Promise.all([
    ask(disk, 0, head(1, 1, new Uint8Array(512).fill(9)), 1), ask(disk, 0, head(4, 0), 1), ask(disk, 0, head(0, 1), 513)]);
  assert.deepEqual(log, ['write', 'flush', 'read']);
  assert.deepEqual([wrote![0], flushed![0], read![0], read![512]], [0, 0, 9, 0]);
  assert.equal((await ask(disk, 0, head(0, 4), 513))[512], 1, 'past the end');
  assert.equal((await ask(disk, 0, head(1, 0, new Uint8Array(100)), 1))[0], 1, 'part of a sector');
  assert.equal((await ask(disk, 0, head(77, 0), 1))[0], 2);
  broken = true;
  assert.equal((await ask(disk, 0, head(0, 0), 513))[512], 1);
});

test('a channel carries bytes both ways, keeps what has no room, and can hold the guest back', async () => {
  let send!: (bytes: Uint8Array) => void, release!: () => void;
  const heard: string[] = [];
  const device = virtioChannels([{name: 'line', attached(to) { send = to; }, receive(bytes) {
    heard.push(decoder.decode(bytes));
    if (heard.length === 2) return new Promise<void>(resolve => { release = resolve; });
  }}]);
  device.attached!({configure() {}});
  const control = (event: number, port: number, value: number) => { const b = new Uint8Array(8); b[0] = port; b[4] = event; b[6] = value; return b; };
  const told = Array.from({length: 3}, () => ask(device, 2, new Uint8Array(), 64));
  await ask(device, 3, control(0, 0, 1), 0);
  await ask(device, 3, control(3, 1, 1), 0);
  const [add, name, open] = await Promise.all(told);
  assert.deepEqual([add![4], name![4], decoder.decode(name!.subarray(8)), open![4]], [1, 7, 'line', 6]);
  send(encoder.encode('hello'));
  send(encoder.encode('!'));
  assert.equal(decoder.decode(await ask(device, 4, new Uint8Array(), 3)), 'hel');
  assert.equal(decoder.decode(await ask(device, 4, new Uint8Array(), 3)), 'lo');
  assert.equal(decoder.decode(await ask(device, 4, new Uint8Array(), 3)), '!');
  await ask(device, 5, encoder.encode('one'), 0);
  let taken = false;
  const second = ask(device, 5, encoder.encode('two'), 0).then(() => { taken = true; });
  await new Promise(resolve => setTimeout(resolve, 5));
  assert.equal(taken, false);
  release();
  await second;
  assert.deepEqual(heard, ['one', 'two']);
});
