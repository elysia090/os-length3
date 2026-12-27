// The model's own reading, where config.json is a set of things asked and not a list of changes to make.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {asks, Refused} from './model.ts';

const limit = (type: string, hard = 1024) => ({type, soft: 1024, hard});
const config = (rlimits?: ReturnType<typeof limit>[]) => new TextEncoder().encode(JSON.stringify({
  ociVersion: '1.2.0',
  process: {args: ['/program'], cwd: '/', rlimits},
  root: {path: 'rootfs'},
  linux: {namespaces: ['mount', 'pid', 'ipc', 'uts', 'network'].map((type) => ({type}))},
}));

test('a bundle refuses duplicate rlimit types, even when their values agree', () => {
  for (const limits of [
    [limit('RLIMIT_NOFILE'), limit('RLIMIT_NOFILE')],
    [limit('RLIMIT_NOFILE'), limit('RLIMIT_NOFILE', 2048)],
    [limit('RLIMIT_NOFILE'), limit('RLIMIT_CORE'), limit('RLIMIT_NOFILE')],
  ]) {
    assert.throws(() => asks(config(limits)), {
      constructor: Refused,
      message: 'config.json: process.rlimits: one kind is there twice',
    });
  }
});

test('a bundle keeps distinct rlimits and permits no limits', () => {
  assert.deepEqual(asks(config()).limits, []);
  assert.deepEqual(asks(config([])).limits, []);
  assert.deepEqual(asks(config([limit('RLIMIT_NOFILE'), limit('RLIMIT_CORE', 2048)])).limits, [
    {what: 7, now: 1024n, most: 1024n},
    {what: 4, now: 1024n, most: 2048n},
  ]);
});

test('a rejected bundle in shared memory still gives the OCI error, rather than a host decoding error', () => {
  const text = config([limit('RLIMIT_NOFILE'), limit('RLIMIT_NOFILE')]);
  const shared = new Uint8Array(new SharedArrayBuffer(text.length));
  shared.set(text);
  assert.throws(() => asks(shared), {constructor: Refused, message: 'config.json: process.rlimits: one kind is there twice'});
});

const base = JSON.stringify({ociVersion: '1.2.0', process: {args: ['/program'], cwd: '/'}, root: {path: 'rootfs'}, linux: {namespaces: ['mount','pid','ipc','uts','network'].map((type) => ({type}))}});
const withValue = (value: string) => base.slice(0, -1) + ',"extension":' + value + '}';
const encoded = (value: string) => new TextEncoder().encode(value);
test('the config buffer reserves one byte for the terminating NUL', () => {
  const text = new Uint8Array(1 << 20).fill(32);
  text.set(config());
  assert.deepEqual(asks(text.subarray(0, -1)), asks(config()));
  assert.throws(() => asks(text), {constructor: Refused, message: 'config.json: it is longer than is read'});
});

test('devpts keeps the last max option only if it fits the per-box cap', () => {
  for (const [options, expected] of [
    [[], 'max=256'],
    [['max=255'], 'max=255'],
    [['max=256'], 'max=256'],
    [['max=257'], 'max=257,max=256'],
    [['max=257', 'max=255'], 'max=257,max=255'],
    [['max=255', 'max=257'], 'max=255,max=257,max=256'],
  ] as const) {
    const mounts = [{destination: '/dev/pts', type: 'devpts', source: 'devpts', options}];
    const box = asks(encoded(JSON.stringify({...JSON.parse(base), mounts})));
    assert.equal(box.mounts.find((m) => m.type === 'devpts')?.data, expected);
  }
});

const invalidValues = ['bananas', '01', '-01', '-.1', '1.', '1e', '[1,]', '[1 2]', '{"x" 1}', '{,"x":1}', '[}', '{]'];
test('unknown extension fields still obey the independent JSON grammar', () => {
  for (const value of invalidValues) {
    const text = withValue(value);
    assert.throws(() => JSON.parse(text), SyntaxError);
    assert.throws(() => asks(encoded(text)), Refused, value);
  }
  for (const value of ['null', 'true', '-1.2e+3', '[null,{},[]]', '{"a":[true,"value"]}', '"\\u0000"']) {
    const text = withValue(value); JSON.parse(text); assert.doesNotThrow(() => asks(encoded(text)), value);
  }
});
test('version and device restrictions are applied or refused, never ignored', () => {
  assert.throws(() => asks(encoded(base.replace('"1.2.0"', '"2.0.0"'))), Refused);
  assert.throws(() => asks(encoded(base.replace('"ociVersion":"1.2.0",', ''))), Refused);
  const config = JSON.parse(base);
  config.linux.resources = {devices: [{allow: false, type: 'c', major: 1, minor: 3, access: 'r'}]};
  assert.throws(() => asks(encoded(JSON.stringify(config))), /device rules are not enforced/);
});
