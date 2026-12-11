import assert from 'node:assert/strict';
import {test} from 'node:test';
import {parseSystemRelease} from './system-release.ts';

const hash = 'e'.repeat(64);
const extent = (name: string, bytes = 1) => ({
  file: name + '.object', bytes, sha256: hash, chunkBytes: 65536,
  chunks: Array.from({length: Math.ceil(bytes / 65536)}, () => hash),
});
const manifest = () => ({
  format: 'linux-release-v1', cpu: 'x86-64-v2', ramBytes: 512 << 20, command: 'console=ttyS0',
  objects: {kernel: extent('kernel', 65537), initramfs: extent('initramfs'), vm: extent('vm'),
    compiler: extent('compiler'), system: null as ReturnType<typeof extent> | null},
});
const parse = (value: unknown) => parseSystemRelease(new TextEncoder().encode(JSON.stringify(value)));

test('the independent staging format reads partial final extents and explicit absence of a disk', () => {
  const input = manifest();
  assert.equal(parse(input).objects.system, null);
  input.objects.system = extent('system', 65536);
  const released = parse(input);
  assert.deepEqual(released.objects.system, input.objects.system);
  assert.equal(released.objects.kernel.chunks.length, 2);
  assert.equal(released.ramBytes, input.ramBytes);
  assert.equal(released.command, input.command);
});

test('staging requires the exact object roles, named assets, digest shape and complete extent coverage', () => {
  const valid = manifest();
  for (const kernel of [
    {...valid.objects.kernel, file: 'vm.object'},
    {...valid.objects.kernel, chunks: [hash]},
    {...valid.objects.kernel, chunks: [hash, hash, hash]},
    {...valid.objects.kernel, sha256: 'z'.repeat(64)},
    {...valid.objects.kernel, chunkBytes: 1},
    {...valid.objects.kernel, bytes: 0},
    {...valid.objects.kernel, hint: false},
  ]) assert.throws(() => parse({...valid, objects: {...valid.objects, kernel}}));
  assert.throws(() => parse({...valid, objects: {...valid.objects, compiler: null}}));
  assert.throws(() => parse({...valid, objects: {...valid.objects, extra: null}}));
  assert.throws(() => parse({...valid, cpu: 'different'}));
  assert.throws(() => parse({...valid, ramBytes: 1}));
  assert.throws(() => parse({...valid, command: 'x\0y'}));
  assert.throws(() => parseSystemRelease(Uint8Array.of(0xff)), /encoded data/i);
});
