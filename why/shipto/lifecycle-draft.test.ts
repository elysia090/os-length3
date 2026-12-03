import assert from 'node:assert/strict';
import {test, type TestContext} from 'node:test';
import {setImmediate as turn} from 'node:timers/promises';
import {browserOnRemote} from '../app/testing/remote.ts';

const b = await browserOnRemote();
const lifecycle = await import('./lifecycle.ts');
const path = 'note.txt', before = 'before\n', edit = 'saved locally\n';

async function seed(repo: string) {
  await b.store.create(repo, '');
  await b.put(repo, path, before);
  await b.draft.sync(repo);
  return (await b.history.cut(repo, null, 'Feat: initial', '')).id;
}

/** Clock/control at the edge only: the draft, blob, and revision really go to the in-process Remote. */
function countSends(t: TestContext, repo: string, admit: () => Promise<Response | undefined> = async () => undefined) {
  let sent = 0;
  const fetch = globalThis.fetch;
  t.mock.method(globalThis, 'fetch', (async (req, init) => {
    if (req === b.URL + '/v1/repos/' + repo + '/draft' && init?.method === 'PATCH') {
      sent++;
      const response = await admit();
      if (response) return response;
    }
    return fetch(req, init);
  }) as typeof globalThis.fetch);
  return () => sent;
}

test('flush sends a queued edit exactly once, not one withdrawn before admission', {timeout: 15_000}, async (t) => {
  const repo = 'queued-draft';
  const head = await seed(repo);
  const count = countSends(t, repo);
  // A real look sees the saved edit, but its scheduled callback has not run yet.
  t.mock.timers.enable({apis: ['setTimeout']});
  try {
    await b.store.write(repo, path, edit);
    await lifecycle.look();
    assert.equal(count(), 0);
    await lifecycle.flush();
    assert.equal(count(), 1);
    assert.equal((await b.remoteFiles(repo))[path], edit);
    assert.equal((await b.history.log(repo))[0]?.id, head);

    await b.store.write(repo, path, 'withdrawn\n');
    await lifecycle.look();
    lifecycle.forget(repo);
    await lifecycle.flush();
    assert.equal(count(), 1);
    assert.equal(await b.text(repo, path), 'withdrawn\n');
    assert.equal((await b.remoteFiles(repo))[path], edit);
    // Other tests of this file take a look over the same simulated device.
    await b.store.write(repo, path, edit);
  } finally {
    lifecycle.end();
    t.mock.timers.reset();
  }
});

for (const accepted of [true, false]) {
  test(`both flushes join an admitted draft that is ${accepted ? 'accepted' : 'refused'}`, {timeout: 15_000}, async (t) => {
    const repo = accepted ? 'running-draft' : 'refused-draft';
    const head = await seed(repo);
    const admitted = Promise.withResolvers<void>();
    const reply = Promise.withResolvers<void>();
    const expected = accepted ? 'synced' : 'offline';
    const reported = Promise.withResolvers<void>();
    const unlisten = lifecycle.onSync(() => {
      if (lifecycle.repoState(repo)?.where === expected) reported.resolve();
    });
    const count = countSends(t, repo, async () => {
      admitted.resolve();
      await reply.promise;
      return accepted ? undefined : Response.json({error: 'Fixture Remote is unavailable'}, {status: 503});
    });
    t.after(() => { reply.resolve(); unlisten(); lifecycle.end(); });
    await b.store.write(repo, path, edit);
    await lifecycle.look();
    await admitted.promise;

    let finished = 0;
    const flushes = [lifecycle.flush(), lifecycle.flush()].map((p) => p.then(() => { finished++; }));
    let beforeReply = -1;
    try {
      await turn();
      beforeReply = finished;
      assert.equal((await b.remoteFiles(repo))[path], before);
    } finally {
      reply.resolve();
      await Promise.all([...flushes, reported.promise]);
    }

    assert.equal(finished, 2);
    assert.equal(count(), 1, 'joining an admitted send must not send a second draft or retry');
    assert.equal(lifecycle.repoState(repo)?.where, expected);
    if (!accepted) assert.ok(lifecycle.repoState(repo)?.error);
    assert.equal(await b.text(repo, path), edit);
    assert.equal((await b.remoteFiles(repo))[path], accepted ? edit : before);
    assert.equal((await b.history.log(repo))[0]?.id, head);
    assert.equal(beforeReply, 0, 'a flush cannot finish while the actual draft reply is held');
  });
}
