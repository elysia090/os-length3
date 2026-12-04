import assert from 'node:assert/strict';
import {randomBytes, randomUUID} from 'node:crypto';
import {expect, type Page, type Worker} from '@playwright/test';
import {publishedWorkerPath} from '../../format/worker-route.ts';

export type DurabilityTrial = 'abrupt' | 'held-error';

function productionWorker(page: Page): Worker {
  const instances = page.workers();
  assert.equal(instances.length, 1);
  assert(new URL(instances[0]!.url()).pathname.endsWith('/' + publishedWorkerPath));
  return instances[0]!;
}

async function physicalFlush(page: Page, worker: Worker, mode: DurabilityTrial) {
  const channel = 'starter-opfs-proof-' + randomUUID();
  await page.evaluate(name => {
    const port = new BroadcastChannel(name);
    const events: string[] = [];
    port.onmessage = ({data}) => events.push(data);
    Object.assign(globalThis, {opfsProof: {port, events}});
  }, channel);
  await worker.evaluate(({name, reject}) => {
    const access = (globalThis as typeof globalThis & {FileSystemSyncAccessHandle: {
      prototype: {flush(this: unknown): void; close(this: unknown): void};
    }}).FileSystemSyncAccessHandle.prototype;
    const flush = access.flush, close = access.close;
    if (typeof flush !== 'function' || typeof close !== 'function') throw new Error('No native OPFS access handle');
    const port = new BroadcastChannel(name);
    const state = {nativeReturns: 0, closes: 0};
    Object.assign(globalThis, {opfsProof: state});
    let first = true, release: (() => void) | undefined;
    port.onmessage = ({data}) => {
      if (data === 'probe' && release) port.postMessage('runnable');
      else if (data === 'release' && release) {const done = release; release = undefined; done();}
      else port.postMessage('invalid gate');
    };
    // Only this test replaces the physical call with an awaitable wrapper.
    // It keeps the real Worker runnable and still calls the genuine native
    // flush on its original bound OPFS handle after explicit release.
    access.flush = function (this: unknown) {
      if (!first) return flush.call(this);
      first = false;
      const gate = new Promise<void>(done => { release = done; });
      port.postMessage('held');
      return gate.then(() => {
        if (reject) { port.postMessage('rejected'); throw new Error('Fixture OPFS FLUSH failed before native call'); }
        flush.call(this);
        ++state.nativeReturns;
        port.postMessage('flushed');
      });
    };
    access.close = function (this: unknown) {
      ++state.closes;
      return close.call(this);
    };
  }, {name: channel, reject: mode === 'held-error'});
  const events = () => page.evaluate(() =>
    (globalThis as typeof globalThis & {opfsProof: {events: string[]}}).opfsProof.events);
  const send = (message: 'probe' | 'release') => page.evaluate(data =>
    (globalThis as typeof globalThis & {opfsProof: {port: BroadcastChannel}}).opfsProof.port.postMessage(data), message);
  const state = () => worker.evaluate(() =>
    (globalThis as typeof globalThis & {opfsProof: {nativeReturns: number; closes: number}}).opfsProof);
  return {events, send, state};
}

export async function exerciseWorkspaceDurability(page: Page, mode: DurabilityTrial,
    reopen: () => Promise<void>, receipts: () => Promise<unknown[]>, ready: unknown[]) {
  const worker = productionWorker(page);
  const challenge = () => page.evaluate(() =>
    (globalThis as typeof globalThis & {systemWorkspaceChallenges: string[]}).systemWorkspaceChallenges);
  const [first] = await challenge();
  assert.match(first ?? '', /^[a-f0-9]{32}$/);
  const token = randomBytes(16).toString('hex');
  const input = page.locator('#line'), status = page.locator('#status'), rows = page.locator('.vt-row');
  const terminalHas = async (marker: string) => (await rows.allTextContents()).map(line => line.trim()).includes(marker);
  const tty = (kind: string) => 'SODS-' + kind + ' ' + token;
  const diagnostic = async (error: unknown, note: string) => {
    const state = await status.innerText({timeout: 1000}).catch(() => 'Browser renderer unavailable');
    const rendered = await page.locator('#output').innerText({timeout: 1000}).catch(() => '');
    const trace = await page.evaluate(() =>
      (globalThis as typeof globalThis & {systemPromptTrace: {output: string; input: string[]}}).systemPromptTrace)
      .catch(() => undefined);
    throw new Error([note, state, 'TTY input: ' + JSON.stringify(trace?.input), 'Worker output bytes: ' +
      JSON.stringify(trace?.output.slice(-6000)), 'Rendered terminal:', rendered.slice(-6000)].join('\n'), {cause: error});
  };
  const expectMarker = (kind: string) => expect.poll(() => terminalHas(tty(kind)), {timeout: 60_000}).toBe(true)
    .catch(error => diagnostic(error, 'Missing exact guest marker: ' + tty(kind)));
  const command = async (line: string) => {
    await input.focus();
    await expect(input).toBeFocused();
    await page.keyboard.insertText(line);
    await input.press('Enter');
  };
  await command("printf '\\nSODS-DISPATCH %s\\n' '" + token + "'");
  await expectMarker('DISPATCH');
  await command('/usr/bin/ricebox-workspace-durability write ' + token);
  await expectMarker('HELPER');
  await expectMarker('FSYNC-ARM');
  const gate = await physicalFlush(page, worker, mode);
  await input.press('Enter');
  await expect.poll(gate.events, {timeout: 60_000}).toEqual(['held'])
    .catch(error => diagnostic(error, 'File fsync did not reach its physical flush'));
  const began = performance.now();
  await gate.send('probe');
  await expect.poll(gate.events, {timeout: 2_000}).toEqual(['held', 'runnable']);
  await new Promise(resolve => setTimeout(resolve, 100));
  const milliseconds = performance.now() - began;
  assert(milliseconds >= 99, 'Physical flush must actually wait during the observation');
  assert(!await terminalHas(tty('FSYNC-FILE')) && !await terminalHas(tty('COMMITTED')));
  assert.deepEqual(await gate.state(), {nativeReturns: 0, closes: 0});
  assert.deepEqual(await receipts(), ready);
  await gate.send('release');
  if (mode === 'held-error') {
    await expect.poll(gate.events, {timeout: 10_000}).toEqual(['held', 'runnable', 'rejected']);
    await expectMarker('IO fsync-file 5');
    assert(!await terminalHas(tty('FSYNC-FILE')) && !await terminalHas(tty('COMMITTED')));
    assert.deepEqual(await gate.state(), {nativeReturns: 0, closes: 0});
    console.log(JSON.stringify({mode, heldMs: Math.round(milliseconds), errno: 5, nativeCall: false}));
  } else {
    await expect.poll(gate.events, {timeout: 10_000}).toEqual(['held', 'runnable', 'flushed']);
    await expectMarker('FSYNC-FILE');
    await expectMarker('COMMITTED');
    assert.deepEqual(await gate.state(), {nativeReturns: 1, closes: 0});
  }

  // No End click, guest shutdown, shell exit, unmount or application close.
  // The active command stays parked, so only Chromium can release the handle.
  await expect(status).toHaveAttribute('data-phase', 'attached');
  assert.deepEqual(await receipts(), ready);
  const death = new Promise<void>(resolve => worker.once('close', () => resolve()));
  await page.evaluate(() => {
    const owner = (globalThis as typeof globalThis & {systemPromptOwner: globalThis.Worker}).systemPromptOwner;
    owner.terminate();
  });
  await death;
  if (mode !== 'abrupt') return;

  console.log('Real Starter: physical flush and guest fsync acknowledged before hard Worker termination; starting a fresh grant');
  await reopen();
  assert.notEqual(productionWorker(page), worker);
  const grants = await challenge();
  assert.equal(grants.length, 1);
  assert.match(grants[0]!, /^[a-f0-9]{32}$/);
  assert.notEqual(grants[0], first, 'The replacement Worker needs an independent real workspace grant');
  // A first command can share its output row with dash's deferred PS1.
  // Start a new line in the real tty, preserving the exact marker check.
  await command("printf '\\n'; /usr/bin/ricebox-workspace-durability verify " + token + ' && exit 37');
  await expectMarker('REOPENED');
  await expect(status).toHaveText('The Linux guest exited (wait status 9472).', {timeout: 60_000});
  assert.deepEqual(await receipts(), [...ready, {type: 'output-boundary'}, {type: 'exit', status: 37 << 8}]);
  console.log(JSON.stringify({mode, heldMs: Math.round(milliseconds), actualFlush: true,
    abruptWorker: true, independentGrant: true, exactBytes: 32}));
}
