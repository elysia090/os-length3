import assert from 'node:assert/strict';
import {test} from 'node:test';
import {OCI_FIELDS, type Shape} from './fields.ts';
import {asks, Refused} from './model.ts';

const bytes = (s: string) => new TextEncoder().encode(s);
const base = {
  ociVersion: '1.2.1',
  process: {
    cwd: '/', args: ['/probe'], user: {uid: 0, gid: 0},
    terminal: true, consoleSize: {height: 31, width: 97},
    capabilities: {bounding: ['CAP_KILL']},
    rlimits: [{type: 'RLIMIT_NOFILE', soft: 32, hard: 32}],
  },
  root: {path: 'rootfs', readonly: true},
  mounts: [{destination: '/proc', type: 'proc', source: 'proc'}],
  hooks: {prestart: []},
  linux: {
    namespaces: ['mount', 'pid', 'ipc', 'uts', 'network', 'user'].map((type) => ({type})),
    uidMappings: [{containerID: 0, hostID: 1000, size: 1}], gidMappings: [{containerID: 0, hostID: 1000, size: 1}],
    resources: {devices: []},
  },
};
type Path = readonly (number | string)[];
const shapes: readonly [Shape, Path][] = [
  ['SPEC', []], ['PROCESS', ['process']], ['CONSOLE', ['process', 'consoleSize']],
  ['USER', ['process', 'user']], ['CAPABILITIES', ['process', 'capabilities']],
  ['RLIMIT', ['process', 'rlimits', 0]], ['ROOT', ['root']], ['MOUNT', ['mounts', 0]],
  ['LINUX', ['linux']], ['NAMESPACE', ['linux', 'namespaces', 0]], ['RESOURCES', ['linux', 'resources']],
  ['ID_MAPPING', ['linux', 'uidMappings', 0]], ['ID_MAPPING', ['linux', 'gidMappings', 0]], ['HOOKS', ['hooks']],
];
function property(path: Path, key: string, value: unknown): string {
  const config = structuredClone(base);
  const object = path.reduce<object>((o, k) => Reflect.get(o, k) as object, config);
  Reflect.defineProperty(object, key, {value, enumerable: true, writable: true, configurable: true});
  return JSON.stringify(config);
}
const refused = (text: string, reason: string): void => {
  assert.throws(() => asks(bytes(text)), (e) => e instanceof Refused && e.message.includes(reason), text);
};

test('the lists of names are all read, and names have distinct folds', () => {
  assert.deepEqual(Object.keys(OCI_FIELDS).toSorted(), [...new Set(shapes.map(([shape]) => shape))].toSorted());
  assert.equal(Object.values(OCI_FIELDS).flat().length, 87);
  for (const names of Object.values(OCI_FIELDS)) {
    assert.equal(new Set(names.map((s) => s.toLowerCase())).size, names.length);
    assert.ok(names.every((s) => /^[A-Za-z]+$/.test(s)));
  }
});

test('metadata in any of the named OCI objects has no effect', () => {
  const expected = asks(bytes(JSON.stringify(base)));
  for (const [, path] of shapes) {
    assert.deepEqual(asks(bytes(property(path, 'x-説明', {values: [1e8, null, {}]}))), expected);
  }
  for (const name of ['', 'SeccompExtension', 'ｓeccomp', ...[1, 7, 8, 9, 15, 16, 17, 1024, 65536].map((n) => 'z'.repeat(n))]) {
    assert.deepEqual(asks(bytes(property(['linux'], name, [true, false, null]))), expected);
  }
});

test('no noncanonical spelling of a known effect can be ignored as metadata', () => {
  for (const [shape, path] of shapes) {
    for (const name of OCI_FIELDS[shape]) {
      const alias = name.toUpperCase();
      refused(property(path, alias, {}), 'it asks what is not done here: ');
      const simpleFold = name.replace(/[sSkK]/, (c) => /[sS]/.test(c) ? 'ſ' : 'K');
      if (simpleFold !== name) {
        const raw = property(path, simpleFold, {});
        refused(raw, 'it asks what is not done here: ');
        refused(raw.replaceAll('ſ', '\\u017f').replaceAll('K', '\\u212a'), 'it asks what is not done here: ');
      }
    }
  }
});

test('known unsupported names, nonempty hook stages, and unknown enum values still fail', () => {
  const unsupported = {
    PROCESS: ['commandLine', 'apparmorProfile', 'selinuxLabel', 'oomScoreAdj', 'scheduler', 'ioPriority', 'execCPUAffinity'],
    LINUX: ['sysctl', 'cgroupsPath', 'devices', 'seccomp', 'rootfsPropagation', 'mountLabel', 'intelRdt', 'personality', 'timeOffsets'],
    MOUNT: ['uidMappings', 'gidMappings'],
    RESOURCES: OCI_FIELDS.RESOURCES.filter((name) => name !== 'devices'),
  };
  const expected = asks(bytes(JSON.stringify(base)));
  for (const [shape, path] of shapes) {
    for (const name of unsupported[shape as keyof typeof unsupported] ?? []) {
      refused(property(path, name, {}), 'it asks what is not done here: ');
      assert.deepEqual(asks(bytes(property(path, name, null))), expected);
    }
  }
  for (const name of OCI_FIELDS.HOOKS) refused(property(['hooks'], name, [{path: '/unused'}]), 'hooks: none is run yet');
  refused(property(['process', 'capabilities'], 'bounding', ['CAP_UNKNOWN']), 'no such name: ');
  refused(property(['process', 'rlimits', 0], 'type', 'RLIMIT_UNKNOWN'), 'no such name: ');
  refused(property(['linux', 'namespaces', 0], 'type', 'unknown'), 'no such namespace is made here: ');
  refused(property(['mounts', 0], 'type', 'unknown'), 'no such kind is mounted in a box: ');
});
