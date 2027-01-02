import assert from 'node:assert/strict';
import {test} from 'node:test';
import {parseSystemRelease} from '../system-release.ts';

const object = (name: string, bytes = 1) => ({file: name + '.object', bytes, sha256: 'e'.repeat(64)});
const manifest = () => ({
  format: 'linux-release-v2', ramBytes: 512 << 20, command: 'console=ttyS0',
  objects: {kernel: object('kernel', 65537), initramfs: object('initramfs'), compiler: object('compiler')},
});
const parse = (value: unknown) => parseSystemRelease(new TextEncoder().encode(JSON.stringify(value)));

test('a staged capsule names its three objects, its memory and its command', () => {
  const {format: _, ...said} = manifest();
  assert.deepEqual(parse(manifest()), said);
});

test('staging requires the exact object roles, named assets, digests and sizes', () => {
  const valid = manifest();
  for (const kernel of [
    {...valid.objects.kernel, file: 'compiler.object'},
    {...valid.objects.kernel, sha256: 'z'.repeat(64)},
    {...valid.objects.kernel, bytes: 0},
    {...valid.objects.kernel, hint: false},
  ]) assert.throws(() => parse({...valid, objects: {...valid.objects, kernel}}));
  assert.throws(() => parse({...valid, objects: {...valid.objects, compiler: null}}));
  assert.throws(() => parse({...valid, objects: {...valid.objects, extra: null}}));
  assert.throws(() => parse({...valid, format: 'linux-release-v1'}));
  assert.throws(() => parse({...valid, ramBytes: 1}));
  assert.throws(() => parse({...valid, command: 'x\0y'}));
  assert.throws(() => parseSystemRelease(Uint8Array.of(0xff)), /encoded data/i);
});
