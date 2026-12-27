import assert from 'node:assert/strict';
import {test} from 'node:test';
import {setTimeout as after} from 'node:timers/promises';
import {FirstPrompt, PromptState, waitsAt} from './prompt.ts';

test('the prompt line waited at is one line, however many times the shell said it', () => {
  assert.equal(waitsAt('test $ '), 'test $ ');
  assert.equal(waitsAt('test/src $ '), 'test/src $ ');
  // Lines read one at a time: the shell waited at each, and wrote nothing between.
  assert.equal(waitsAt('test $ test $ test $ '), 'test $ ');
  assert.equal(waitsAt('iteration=1'), '');
  assert.equal(waitsAt('$ '), '');
});

test('a shell that frames its prompt waits at its end, one that only says D once text follows', () => {
  const framed = new PromptState();
  framed.ended();
  framed.edge('start');
  framed.wrote('two\nlines> ');
  assert.equal(framed.ready, null);
  assert.equal(framed.edge('end'), true);
  assert.equal(framed.ready, 'lines> ');
  const again = framed.sent();
  assert.equal(framed.ready, null);
  again();
  assert.equal(framed.ready, 'lines> ');
  framed.sent();
  framed.wrote('looks like $ ');
  framed.ended();
  framed.wrote('and this $ ');
  assert.equal(framed.ready, null, 'only its own frame is its prompt');

  const older = new PromptState();
  older.wrote('x $ ');
  assert.deepEqual([older.reports, older.ready], [false, null]);
  older.ended();
  older.wrote('mine');
  older.wrote('> ');
  assert.equal(older.ready, 'mine> ');
});

test('what was sent before the first prompt goes once it is there, also where nothing is drawn, unless stopped', async t => {
  const was = Object.getOwnPropertyDescriptor(globalThis, 'requestAnimationFrame');
  Object.defineProperty(globalThis, 'requestAnimationFrame', {configurable: true, value: () => 0});
  t.after(() => { if (was) Object.defineProperty(globalThis, 'requestAnimationFrame', was); else Reflect.deleteProperty(globalThis, 'requestAnimationFrame'); });
  const sent: string[] = [], first = new FirstPrompt(), stopped = new FirstPrompt();
  for (const one of [first, stopped]) { one.hold('make\n'); one.heard(true, lines => sent.push(lines)); }
  stopped.discardInput();
  assert.deepEqual(sent, []);
  await after(200);
  assert.deepEqual(sent, ['make\n']);
});
