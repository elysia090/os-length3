import assert from 'node:assert/strict';
import {test} from 'node:test';
import {Parser} from './parser.ts';

test('the parser hands over an OSC whole, and drops a DCS', () => {
  const said: string[] = [];
  const p = new Parser({print: (t) => said.push(`p:${t}`), control: () => {}, esc: () => {}, csi: () => {}, osc: (t) => said.push(`o:${t}`), charset: () => {}});
  p.write('a\x1b]0;title\x07b\x1bPq#0;stuff\x1b\\c');
  assert.deepEqual(said, ['p:a', 'o:0;title', 'p:b', 'p:c']);
});
