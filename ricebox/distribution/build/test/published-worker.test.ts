import assert from 'node:assert/strict';
import test from 'node:test';
import {fileURLToPath} from 'node:url';
import {buildPublishedWorker} from '../published-worker.ts';
import {cpuModulePath, publishedCpuPath, publishedWorkerPath} from '../../format/worker-route.ts';
import {stagedPublishedWorker} from '../../runtime/staged-worker.ts';

test('the common producer has deterministic bytes and only the published entry and CPU closure', async () => {
  const repository = fileURLToPath(new URL('../../../../', import.meta.url));
  const first = await buildPublishedWorker(repository);
  const second = await buildPublishedWorker(repository);
  assert.deepEqual(first, second);
  assert.ok(first.has(publishedWorkerPath) && first.has(publishedCpuPath));
  assert.ok([...first.keys()].every(path => path === publishedWorkerPath || cpuModulePath.test(path)));
  assert.doesNotMatch(first.get(publishedWorkerPath)!.toString('utf8'), /^import\s.+from\s/m);
});

test('the staged constructor owns one literal Module Worker at the same-origin nested site', () => {
  const seen: {url: string; options: WorkerOptions}[] = [];
  const values = {location: new URL('https://example.test/docs/'), Worker: class {
    constructor(url: URL, options: WorkerOptions) { seen.push({url: url.href, options}); }
  }};
  const old = Object.fromEntries(Object.keys(values).map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  try {
    for (const [key, value] of Object.entries(values)) Object.defineProperty(globalThis, key, {value, configurable: true});
    stagedPublishedWorker(new URL('https://example.test/docs/example/linux/'));
    assert.deepEqual(seen, [{url: 'https://example.test/docs/example/linux/' + publishedWorkerPath, options:{type:'module'}}]);
    for (const invalid of ['https://external.test/', 'https://u@example.test/', 'https://example.test?old',
      'https://example.test/#old', 'https://example.test/file', 'file:///var/site/']) {
      assert.throws(() => stagedPublishedWorker(new URL(invalid)), /Invalid published Worker site/);
    }
    assert.equal(seen.length, 1);
  } finally {
    for (const [key, descriptor] of Object.entries(old)) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  }
});
