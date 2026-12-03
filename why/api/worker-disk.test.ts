import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import {test} from 'node:test';

// Exercise the actual orchestration, without compiling the product's WASM or replacing its source with a model.
const source = readFileSync(new URL('./worker.ts', import.meta.url), 'utf8');
const between = (start: string, end: string) => source.slice(source.indexOf(start), source.indexOf(end, source.indexOf(start)));
const code = stripTypeScriptTypes(between('async function persist(', '/** Under the lock:')
  + between('async function call(', '/**\n * As the reader:')
  + between('async function calls(', 'interface Call '));
const make = new Function('state', `
  let seen = 0, reader = false, behind = false, database, tab = 'test';
  const READS = new Set(['read']);
  const recordFor = () => undefined;
  const fs = {get dirty() { return state.dirty; }, flush() { if (state.flushError) throw new Error('lazy read failed'); state.dirty = false; return {put: [], removed: []}; }};
  const channel = {postMessage() {}};
  const said = e => e.message;
  const locked = f => f();
  const current = async () => { state.reloads++; if (state.noDb) return null; seen = state.generation; state.memory = state.disk; return {}; };
  const readInRepos = async () => {};
  const run = async (name) => { state.observed.push(state.memory); if (name === 'repo_replace_kind' && state.partial) { state.memory = 'staged'; state.dirty = true; return {error: 'cannot install'}; } if (name === 'write' || name === 'state_set') { state.memory = 'changed'; state.dirty = true; } return {ok: state.memory}; };
  const keep = async () => { if (state.failWrite) { state.failWrite = false; throw new Error('commit failed'); } state.disk = state.memory; state.generation++; };
  const read = async () => { throw new Error('not used'); };
  ${code}
  return {call, calls, persist, seen: () => seen};
`);
test('later calls in a batch reload after a failed disk commit', async () => {
  const state = {memory: 'old', disk: 'old', generation: 0, reloads: 0, dirty: false, failWrite: true, observed: []};
  const worker = make(state);
  const answers = await worker.calls([{name: 'write'}, {name: 'read'}]);
  assert.match(answers[0].error, /commit failed/);
  assert.equal(answers[1].ok, 'old');
  assert.equal(state.reloads, 2);
});
test('failure materializing dirty file bytes invalidates the in-memory view', async () => {
  const worker = make({dirty: true, flushError: true});
  assert.match((await worker.persist({}, {ok: true})).error, /lazy read failed/);
  assert.equal(worker.seen(), -1);
});

test('single and batched Home writes require durable storage before even changing worker memory', async () => {
  const state = {memory: 'old', disk: 'old', generation: 0, reloads: 0, dirty: false, noDb: true, observed: []};
  const worker = make(state);
  assert.match((await worker.call('state_set', {})).error, /IndexedDB/);
  assert.deepEqual(state.observed, []);
  const [denied, read] = await worker.calls([{name: 'state_set'}, {name: 'read'}]);
  assert.match(denied.error, /IndexedDB/);
  assert.equal(read.ok, 'old');
  assert.deepEqual(state.observed, ['old']); // Only the read reached the core.
  assert.equal(state.disk, 'old');
  assert.equal(state.dirty, false);
  state.noDb = false;
  assert.deepEqual(await worker.call('state_set', {}), {ok: 'changed'});
  assert.equal(state.disk, 'changed');
  assert.equal(state.generation, 1);
});

test('single and batched Prompt replacements never erase an original on a temporary filesystem', async () => {
  const state = {memory: 'old', disk: 'old', generation: 0, reloads: 0, dirty: false, noDb: true, observed: []};
  const worker = make(state);
  assert.match((await worker.call('repo_replace_kind', {})).error, /IndexedDB/);
  const [denied, read] = await worker.calls([{name: 'repo_replace_kind'}, {name: 'read'}]);
  assert.match(denied.error, /IndexedDB/);
  assert.equal(read.ok, 'old');
  assert.deepEqual(state.observed, ['old']); // Only the read reached the core.
  assert.equal(state.disk, 'old');
  assert.equal(state.dirty, false);
});


test('a rejected staged replacement is discarded, not persisted as a partial filesystem', async () => {
  const state = {memory: 'old', disk: 'old', generation: 0, reloads: 0, dirty: false, partial: true, observed: []};
  const worker = make(state);
  assert.match((await worker.call('repo_replace_kind', {})).error, /cannot install/);
  assert.equal(worker.seen(), -1);
  assert.equal(state.disk, 'old');
  assert.equal(state.generation, 0);
});
