import assert from 'node:assert/strict';
import test from 'node:test';
import {formatSystemPromptExit, openSystemPrompt} from '../system-prompt-client.ts';

test('terminal display distinguishes ordinary exit codes from Linux signals', () => {
  for (const [status, code] of [[0, 0], [9472, 37], [18688, 73], [35072, 137], [0xff00, 255]] as const)
    assert.equal(formatSystemPromptExit(status), `Linux guest exited with code ${code}.`);
  for (const [status, signal] of [[9, 9], [0x8b, 11], [64, 64]] as const)
    assert.equal(formatSystemPromptExit(status), `Linux guest terminated by signal ${signal}.`);
  for (const status of [-1, NaN, 1.5, 0x10000, 0x80, 65, 0x0109, 0x137f, 0xffff])
    assert.throws(() => formatSystemPromptExit(status), /Invalid final Linux guest wait status/);
});

test('the shared system terminal only opens input for READY and acknowledges the verified output prefix', async t => {
  const url = new URL('https://example.test/product/');
  let owner!: WorkerStub;
  class WorkerStub extends EventTarget {
    readonly messages: object[] = [];
    terminated = false;
    constructor(url: URL) {
      super();
      assert.equal(url.href, 'https://example.test/product/ricebox-js/distribution/runtime/system-worker.js');
      owner = this;
    }
    postMessage(message: {type: string}) {
      this.messages.push(message);
      if (message.type === 'retire') this.heard({type: 'retired'});
    }
    heard(data: object) { this.dispatchEvent(new MessageEvent('message', {data})); }
    terminate() { this.terminated = true; }
  }
  const keys = ['Worker', 'location'] as const;
  const prior = keys.map(name => Object.getOwnPropertyDescriptor(globalThis, name));
  t.after(() => keys.forEach((name, i) => {
    const descriptor = prior[i];
    if (descriptor) Object.defineProperty(globalThis, name, descriptor);
    else Reflect.deleteProperty(globalThis, name);
  }));
  Object.defineProperty(globalThis, 'Worker', {value: WorkerStub, configurable: true});
  Object.defineProperty(globalThis, 'location', {value: url, configurable: true});
  const log: unknown[] = [];
  const view = {
    booting: () => log.push('booting'), ready: () => log.push('ready'),
    output: (bytes: Uint8Array) => log.push([...bytes]), boundary: () => log.push('boundary'),
    exit: (status: number) => log.push(status), failed: (error: string) => log.push(error),
  };
  const pin = '8'.repeat(64), line = Uint8Array.of(3, 4, 13, 26);
  const good = openSystemPrompt(url, pin, 80, 24, view);
  try {
    assert.deepEqual(owner.messages, [{type: 'activate', releaseSha256: pin, cols: 80, rows: 24}]);
    assert.equal(good.send(line), false);
    owner.heard({type: 'boot-assets'});
    owner.heard({type: 'output', epoch: 0, bytes: Uint8Array.of(42)});
    assert.equal(good.send(line), false);
    owner.heard({type: 'ready'});
    assert(good.send(line));
    owner.heard({type: 'output-boundary', sentBytes: 1});
    assert.equal(good.send(line), false);
    owner.heard({type: 'exit', status: 9472});
    assert.deepEqual(owner.messages.slice(1), [{type: 'drained', n: 1}, {type: 'input', bytes: line}]);
    assert.deepEqual(log, ['booting', [42], 'ready', 'boundary', 9472]);
  } finally { await good.close(); }
  assert.deepEqual(owner.messages.at(-1), {type: 'retire'});
  assert(owner.terminated);
  const bad = openSystemPrompt(url, pin, 80, 24, view);
  try {
    owner.heard({type: 'ready'});
    assert.equal(good.send(line), false);
    assert.equal(bad.send(line), false);
    assert.equal(log.at(-1), 'Unexpected system Prompt receipt');
    owner.heard({type: 'boot-assets'});
    assert.equal(log.at(-1), 'Unexpected system Prompt receipt');
  } finally { await bad.close(); }
});
