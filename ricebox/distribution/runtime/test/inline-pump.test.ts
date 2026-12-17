import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {gzipSync} from 'node:zlib';
import {said} from '../../../tslinux/kernel/waiting.ts';
import type {Held} from '../../../tslinux/kernel/parts.ts';
import {deployedCode} from '../deployed-code.ts';
import {inlinePump} from '../inline-pump.ts';
import {WorkerLifetime} from '../worker-lifetime.ts';

type Timer = {at: number; live: boolean; wake(): void};
function clock() {
  let now = 0;
  const timers: Timer[] = [];
  return {
    now: () => now,
    live: () => timers.filter(t => t.live),
    timer(wake: () => void, delay: number) {
      const t = {at: now + delay, wake, live: true};
      timers.push(t);
      return () => { t.live = false; };
    },
    step(to: number) {
      assert.ok(now <= to);
      now = to;
      // Timers installed by this turn fire on a later turn.
      for (const t of timers.slice()) if (t.live && t.at <= now) {
        t.live = false;
        t.wake();
      }
    },
  };
}

const held: Held = {guest: 0, translations: 0, translator: 0, files: 0, spare: 0, total: 0, spareTranslator: 0};
const stored = new Uint8Array(gzipSync(Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0)));
const sha256 = createHash('sha256').update(stored).digest('hex');
const programs = new Map([['origin', {program: {path: '/bin/app', sha256,
  wasm: {path: `blobs/${sha256}.bin`, sha256, size: stored.length, bytes: 8}}}]]);

for (const first of ['deadline', 'read'] as const) {
  test(`an authenticated image read and the inline deadline both wake: ${first} first`, async t => {
    const owner = {}, clk = clock(), lifetime = new WorkerLifetime();
    const fetching = Promise.withResolvers<void>(), response = Promise.withResolvers<Response>();
    const notified = Promise.withResolvers<void>();
    let until: number | undefined = 25, attached = false;
    const events: string[] = [], reasons: string[] = [];
    const pump = inlinePump({
      ...clk,
      current: (k: object) => k === owner && lifetime.accepting,
      run() {
        if (until !== undefined && clk.now() >= until) {
          events.push('deadline');
          until = undefined;
        }
        if (!attached && !reader.reading()) {
          assert.ok(reader.take('origin')?.module instanceof WebAssembly.Module);
          attached = true;
          events.push('read');
        }
        return {waiting: true, until};
      },
      publish(_owner, result) {
        const m = said(result, held, clk.now(), reader.reading() > 0);
        reasons.push(m.type === 'waiting' ? m.for : 'exit');
      },
      failed: error => notified.reject(error),
    });
    const reader = deployedCode(programs, 'https://ricebox.test/', false, () => {
      pump.wake(owner);
      notified.resolve();
    }, () => lifetime.enter('deployed-code-read'), async () => {
      fetching.resolve();
      return response.promise;
    });
    t.after(() => { lifetime.freeze(); pump.close(); reader.close(); });
    assert.equal(reader.take('origin'), undefined);
    await fetching.promise;
    pump.wake(owner);
    const timer = clk.live()[0]!;
    assert.equal(timer.at, 25);
    assert.deepEqual(reasons, ['read']);
    assert.deepEqual(events, []);
    if (first === 'deadline') {
      clk.step(25);
      assert.deepEqual(events, ['deadline']);
      assert.equal(reader.reading(), 1);
    } else clk.step(10);
    response.resolve(new Response(stored));
    await notified.promise;
    if (first === 'read') {
      assert.deepEqual(events, ['read']);
      assert.deepEqual(clk.live(), [timer], 'completion does not create a second timer');
      assert.equal(reasons.at(-1), 'time');
      clk.step(25);
    }
    assert.deepEqual(events, first === 'deadline' ? ['deadline', 'read'] : ['read', 'deadline']);
    assert.equal(reasons.at(-1), 'input');
    assert.deepEqual(clk.live(), []);
  });
}

test('rearming, changing foreground and retiring invalidate every old timer and wake', () => {
  const clk = clock(), lifetime = new WorkerLifetime(), old = {}, next = {};
  const visits: object[] = [];
  let until = 50, current = old;
  const pump = inlinePump({
    ...clk,
    current: k => k === current && lifetime.accepting,
    run(k) { visits.push(k); return {waiting: true, until}; },
    publish() {},
    failed(error) { throw error; },
  });
  pump.wake(old);
  const first = clk.live()[0]!;
  until = 75;
  pump.wake(old);
  const replaced = clk.live()[0]!;
  assert.equal(replaced.at, 75);
  first.wake();
  assert.deepEqual(visits, [old, old]);
  current = next;
  pump.reset();
  pump.wake(next);
  const final = clk.live()[0]!;
  replaced.wake();
  pump.wake(old); // A completion survives replacement, but is not a wake for the new owner.
  assert.deepEqual(visits, [old, old, next]);
  assert.deepEqual(clk.live(), [final]);
  lifetime.freeze();
  pump.close();
  final.wake();
  pump.wake(next);
  assert.deepEqual(visits, [old, old, next]);
  assert.deepEqual(clk.live(), []);
});

test('reentrant wakes are coalesced after publication and cannot restart an exited owner', async () => {
  const clk = clock(), owner = {};
  let turns = 0, publishing = false;
  const pump = inlinePump({
    ...clk,
    current: k => k === owner,
    run() {
      assert.equal(publishing, false);
      return ++turns === 1 ? {waiting: true, until: 25} : {status: 0};
    },
    publish() {
      publishing = true;
      const before = turns;
      pump.wake(owner);
      pump.wake(owner);
      assert.equal(turns, before);
      publishing = false;
    },
    failed(error) { throw error; },
  });
  pump.wake(owner);
  assert.equal(turns, 1);
  await new Promise<void>(resolve => queueMicrotask(resolve));
  assert.equal(turns, 2);
  pump.wake(owner);
  assert.equal(turns, 2);
  assert.deepEqual(clk.live(), []);
});

test('retiring the inline owner cancels its timer and drains authenticated read ownership without another turn', async () => {
  const owner = {}, clk = clock(), lifetime = new WorkerLifetime();
  const fetching = Promise.withResolvers<void>();
  let runs = 0, wakes = 0;
  const pump = inlinePump({
    ...clk,
    current: k => k === owner && lifetime.accepting,
    run() { runs++; return {waiting: true, until: 25}; },
    publish() {},
    failed(error) { throw error; },
  });
  const reader = deployedCode(programs, 'https://ricebox.test/', false, () => {
    wakes++;
    pump.wake(owner);
  }, () => lifetime.enter('deployed-code-read'), (_url, init) => new Promise((_resolve, reject) => {
    init!.signal!.addEventListener('abort', () => reject(init!.signal!.reason), {once: true});
    fetching.resolve();
  }));
  assert.equal(reader.take('origin'), undefined);
  await fetching.promise;
  pump.wake(owner);
  const timer = clk.live()[0]!;
  assert.deepEqual(lifetime.snapshot(), {'deployed-code-read': 1});
  lifetime.freeze();
  pump.close();
  reader.close();
  timer.wake(); // Simulate a timer already delivered to the event queue.
  await lifetime.settledOperations();
  await new Promise<void>(resolve => setImmediate(resolve));
  assert.equal(reader.reading(), 0);
  assert.deepEqual(lifetime.snapshot(), {});
  assert.deepEqual([runs, wakes], [1, 0]);
  assert.deepEqual(clk.live(), []);
});
