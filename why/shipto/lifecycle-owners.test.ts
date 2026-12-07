import assert from 'node:assert/strict';
import {test, type TestContext} from 'node:test';
import {setImmediate as turn} from 'node:timers/promises';
import type {Answer} from '../api/client.ts';
import {browserOnRemote} from '../app/testing/remote.ts';

const key = (name: string, repo: string) => `${name}:${repo}`;
const gates = new Map<string, {ready: (answer: Answer) => void; released: Promise<void>}>();
const calls = new Map<string, number>();

const b = await browserOnRemote({wrapCore: (ask) => async (name, args) => {
  if (typeof args.repo !== 'string') return ask(name, args);
  const k = key(name, args.repo), g = gates.get(k);
  calls.set(k, (calls.get(k) ?? 0) + 1);
  if (g) gates.delete(k);
  const answer = await ask(name, args);
  if (g) {
    // The actual core has completed and released its lock. Delay delivery
    // of its answer, not the work (which may already be on the Remote).
    g.ready(answer);
    await g.released;
  }
  return answer;
}});
const lifecycle = await import('./lifecycle.ts');
const note = 'note.txt', original = 'old owner\n', replacement = 'new owner\n';

function hold(t: TestContext, name: string, repo: string) {
  const ready = Promise.withResolvers<Answer>(), release = Promise.withResolvers<void>();
  const k = key(name, repo);
  assert.ok(!gates.has(k));
  const g = {ready: ready.resolve, released: release.promise};
  gates.set(k, g);
  t.after(() => {
    if (gates.get(k) === g) gates.delete(k);
    release.resolve();
  });
  return {ready: ready.promise, release: release.resolve};
}

const count = (repo: string, name = 'sync_repo') => calls.get(key(name, repo)) ?? 0;
const state = (repo: string) => lifecycle.repoState(repo)?.where;

function clean(t: TestContext, ...repos: string[]) {
  t.after(async () => {
    lifecycle.end();
    await lifecycle.flush();
    lifecycle.end();
    const here = await b.store.names();
    for (const repo of repos) {
      if (here.includes(repo)) await b.store.deleteRepo(repo, []);
      lifecycle.forget(repo);
    }
  });
}

async function create(repo: string, text = original) {
  await b.store.create(repo, '');
  await b.put(repo, note, text);
}

function refuseFirstLookup(t: TestContext, repo: string) {
  let once = true;
  const inProcess = globalThis.fetch;
  t.mock.method(globalThis, 'fetch', (async (req, init) => {
    if (once && req === b.URL + '/v1/repos/' + repo && init?.method === 'GET') {
      once = false;
      return Response.json({error: 'Old operation was refused'}, {status: 503});
    }
    return inProcess(req, init);
  }) as typeof globalThis.fetch);
}

function drain() {
  let finished = false;
  const done = lifecycle.flush().then(() => { finished = true; });
  return {done, finished: () => finished};
}

test('an accepted draft remains on the Remote but cannot revive a deleted local owner', {timeout: 15_000}, async (t) => {
  const repo = 'owner-deleted';
  const send = hold(t, 'sync_repo', repo);
  clean(t, repo);
  await create(repo);
  await lifecycle.look();
  const answer = await send.ready;
  assert.ok('ok' in answer);
  assert.equal((await b.remoteFiles(repo))[note], original);
  assert.equal(state(repo), 'sending');
  const flushed = drain();
  // A genuinely agreed name cannot be renamed. Local deletion is real and
  // does not undo the already accepted Remote draft.
  await assert.rejects(b.store.renameRepo(repo, 'owner-rejected-rename', []));
  await b.store.deleteRepo(repo, []);
  lifecycle.forget(repo);
  assert.ok(!(await b.store.names()).includes(repo));
  assert.equal(flushed.finished(), false);
  send.release();
  await flushed.done;

  assert.equal((await b.remoteFiles(repo))[note], original);
  assert.deepEqual([state(repo), count(repo, 'history_log'), count(repo, 'history_cut')], [undefined, 0, 0]);
});

for (const reuse of [false, true]) {
  test(`an old refusal cannot restore retries after rename${reuse ? ' or displace a new same-name owner' : ''}`, {timeout: 15_000}, async (t) => {
    const repo = reuse ? 'owner-reused' : 'owner-renamed', renamed = repo + '-moved';
    const old = hold(t, 'sync_repo', repo);
    let next: ReturnType<typeof hold> | undefined;
    // Drop all fixture holds before joining their sends in cleanup.
    t.after(() => next?.release());
    clean(t, repo, renamed);
    refuseFirstLookup(t, repo);
    await create(repo);
    await lifecycle.look();
    const refused = await old.ready;
    assert.ok('error' in refused);
    assert.equal(refused.status, 503);
    assert.ok(!(await b.draft.remoteRepos()).some(r => r.name === repo));
    assert.equal(state(repo), 'sending');
    const flushed = drain();
    await b.store.renameRepo(repo, renamed, []);
    lifecycle.forget(repo);
    assert.ok(!(await b.store.names()).includes(repo));
    assert.equal(await b.text(renamed, note), original);
    assert.equal(state(repo), undefined);
    assert.equal(flushed.finished(), false);

    if (reuse) {
      next = hold(t, 'sync_repo', repo);
      await create(repo, replacement);
      await lifecycle.look();
      assert.ok('ok' in await next.ready);
      assert.equal(state(repo), 'sending');
      assert.equal((await b.remoteFiles(repo))[note], replacement);
    }
    const before = count(repo);
    assert.equal(before, reuse ? 2 : 1);
    old.release();
    await flushed.done;
    const afterOld = state(repo);

    next?.release();
    await lifecycle.flush(); // a stale backoff would attempt an extra sync now
    if (reuse) {
      assert.equal(state(repo), 'synced');
      assert.equal(await b.text(repo, note), replacement);
      assert.equal((await b.remoteFiles(repo))[note], replacement);
      assert.equal(count(repo, 'history_cut'), 1); // the legitimate new owner
    }
    assert.equal(await b.text(renamed, note), original);
    assert.deepEqual([afterOld, count(repo)], [reuse ? 'sending' : undefined, before]);
  });
}

test('a history lookup by a forgotten owner cannot follow up with a first commit', {timeout: 15_000}, async (t) => {
  const repo = 'owner-history';
  const log = hold(t, 'history_log', repo);
  clean(t, repo);
  await create(repo);
  await lifecycle.look();
  assert.deepEqual(await log.ready, {ok: []});
  assert.equal(state(repo), 'synced');
  const flushed = drain();
  await b.store.deleteRepo(repo, []);
  lifecycle.forget(repo);
  await turn();
  assert.equal(flushed.finished(), false);
  log.release();
  await flushed.done;

  assert.equal(state(repo), undefined);
  assert.equal(count(repo, 'history_cut'), 0);
  assert.equal((await b.remoteFiles(repo))[note], original);
});

test('an ordinary refusal still records the error and schedules a retry for its current owner', {timeout: 15_000}, async (t) => {
  const repo = 'owner-kept';
  const send = hold(t, 'sync_repo', repo);
  clean(t, repo);
  refuseFirstLookup(t, repo);
  await create(repo);
  await lifecycle.look();
  const refused = await send.ready;
  assert.ok('error' in refused);
  assert.equal(refused.status, 503);
  const flushed = drain();
  await turn();
  assert.equal(flushed.finished(), false);
  send.release();
  await flushed.done;

  assert.equal(state(repo), 'offline');
  assert.match(lifecycle.repoState(repo)?.error ?? '', /503/);
  assert.equal(count(repo), 1);
  await lifecycle.flush();
  assert.equal(count(repo), 2);
  assert.equal(state(repo), 'synced');
  assert.equal((await b.remoteFiles(repo))[note], original);
});
