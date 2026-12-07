import assert from 'node:assert/strict';
import {test} from 'node:test';
import {invoke, writePromptInput, type InputRefusal} from './tauri.ts';

test('native input keeps dispatch order, but waits on its actual write (not a successful enqueue)', async () => {
  const original = Object.getOwnPropertyDescriptor(globalThis, 'window');
  const callbacks = new Map<number, (message: unknown) => void>();
  const calls: {name: string; id: number; text?: string; done?: {id: number}}[] = [];
  let serial = 0;
  const full: InputRefusal = {kind: 'full', message: 'Input is still waiting', written: 0};
  const partial: InputRefusal = {kind: 'write', message: 'Broken pipe', written: 3};
  const delivered = (at: number, error: InputRefusal | null) => {
    const id = calls[at]!.done!.id;
    callbacks.get(id)!({index: 0, message: error});
    callbacks.get(id)!({index: 1, end: true});
  };
  Object.defineProperty(globalThis, 'window', {configurable: true, value: {__TAURI_INTERNALS__: {
    transformCallback(fn: (m: unknown) => void) { callbacks.set(++serial, fn); return serial; },
    unregisterCallback(id: number) { callbacks.delete(id); },
    invoke(name: string, args: Omit<(typeof calls)[number], 'name'>) {
      calls.push({name, ...args});
      if (args.text === 'queue full') {
        callbacks.get(args.done!.id)!({index: 0, end: true});
        return Promise.reject(full);
      }
      return Promise.resolve();
    },
  }}});
  try {
    let settled = false;
    const a = writePromptInput(3, 'typing one').finally(() => { settled = true; });
    const b = writePromptInput(3, 'typing two');
    const refused = assert.rejects(b, (error: unknown) => error === partial);
    await invoke('prompt_interrupt', {id: 3});
    assert.deepEqual(calls.map(c => [c.name, c.id, c.text]),
      [['prompt_input', 3, 'typing one'], ['prompt_input', 3, 'typing two'], ['prompt_interrupt', 3, undefined]]);
    assert.equal(settled, false, 'admission did not complete the first write');
    delivered(0, null);
    delivered(1, partial);
    await Promise.all([a, refused]);
    await assert.rejects(writePromptInput(3, 'queue full'), (error: unknown) => error === full);
    await assert.rejects(writePromptInput(3, '雪'.repeat(350_000)), {kind: 'tooLarge', written: 0});
    assert.equal(calls.length, 4, 'oversized UTF-8 does not enter IPC');
    assert.equal(callbacks.size, 0);
  } finally {
    if (original) Object.defineProperty(globalThis, 'window', original);
    else Reflect.deleteProperty(globalThis, 'window');
  }
});
