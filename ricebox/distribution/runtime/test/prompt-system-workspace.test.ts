import assert from 'node:assert/strict';
import test from 'node:test';
import {promptWorkspace} from '../prompt-system-workspace.ts';

function selected() {
  const calls = {open: 0, close: 0, flush: 0};
  const data = new Uint8Array(1024);
  return {calls, file: {kind: 'file', async createSyncAccessHandle() {
    calls.open++;
    return {
      getSize: () => data.length,
      read: (output: Uint8Array, {at}: {at: number}) => {
        output.set(data.subarray(at, at + output.length));
        return output.length;
      },
      write: (input: Uint8Array, {at}: {at: number}) => {
        data.set(input, at);
        return input.length;
      },
      flush: () => { calls.flush++; },
      close: () => { calls.close++; },
    };
  }}};
}

test('a workspace opens once, only after the exact one-use challenge, with physical byte authority', async () => {
  const {calls, file} = selected();
  let challenge = '';
  const ws = promptWorkspace(value => { challenge = value; }, new AbortController().signal);
  assert.throws(() => ws.offer({type: 'workspace', challenge: '', file}), /stale/);
  const opened = ws.open();
  assert.match(challenge, /^[a-f0-9]{32}$/);
  assert.throws(() => ws.offer({type: 'workspace', challenge: 'obsolete', file}), /stale/);
  assert.throws(() => ws.offer({type: 'workspace', challenge, file: '/ambient/path'}), /selected/);
  assert.equal(calls.open, 0);
  ws.offer({type: 'workspace', challenge, file});
  assert.throws(() => ws.offer({type: 'workspace', challenge, file}), /stale/);
  const volume = await opened;
  assert.equal(calls.open, 1);
  assert.equal(volume.bytes, 1024);
  const exact = new Uint8Array(512).fill(29);
  await volume.write(512, exact);
  const back = new Uint8Array(512);
  await volume.read(512, back);
  assert.deepEqual(back, exact);
  await volume.flush();
  await volume.close();
  assert.deepEqual(calls, {open: 1, close: 1, flush: 1});
  await assert.rejects(ws.open(), /one workspace/);
});

test('cancellation before reply or while its handle opens never leaves a live volume', async () => {
  const control = new AbortController(), {calls, file} = selected();
  let challenge = '';
  const ws = promptWorkspace(value => { challenge = value; }, control.signal);
  const opened = ws.open();
  control.abort();
  await assert.rejects(opened, {name: 'AbortError'});
  assert.throws(() => ws.offer({type: 'workspace', challenge, file}), /stale/);
  assert.equal(calls.open, 0);
  const queued = Promise.withResolvers<void>(), inFlight = new AbortController();
  const follow = promptWorkspace(value => { challenge = value; }, inFlight.signal);
  const invalid = follow.open();
  follow.offer({type: 'workspace', challenge, file: {kind: 'file', async createSyncAccessHandle() {
    inFlight.abort();
    await queued.promise;
    return file.createSyncAccessHandle();
  }}});
  queued.resolve();
  await assert.rejects(invalid, {name: 'AbortError'});
  assert.deepEqual(calls, {open: 1, close: 1, flush: 0});
});
