import assert from 'node:assert/strict';
import test from 'node:test';
import {OwnEcho} from '../own-echo.ts';

const usual = {iflag: 0x500, oflag: 5, lflag: 0x8a3b};
const bytes = (text: string) => new TextEncoder().encode(text), text = (b: Uint8Array) => new TextDecoder().decode(b);

test('the echo of a line is left out, however it is cut', () => {
  const said = 'ls\r\na  b\r\n$ ';
  for (let cut = 0; cut <= said.length; cut++) {
    const echo = new OwnEcho();
    echo.typed(bytes('ls\n'), usual);
    assert.equal(text(echo.shown(bytes(said.slice(0, cut)))) + text(echo.shown(bytes(said.slice(cut)))), 'a  b\r\n$ ');
  }
});

test('several lines come back between what programs write', () => {
  const echo = new OwnEcho();
  echo.typed(bytes('one\nt\x01wo\n'), usual);
  assert.equal(text(echo.shown(bytes('busy one\r\nmore t^Awo\r\nend'))), 'busy more end');
});

test('nothing is waited for where nothing is echoed', () => {
  const echo = new OwnEcho();
  echo.typed(bytes('secret\n'), {...usual, lflag: usual.lflag & ~8});
  echo.typed(bytes('keys'), {...usual, lflag: usual.lflag & ~2});
  assert.equal(text(echo.shown(bytes('keys secret\r\n'))), 'keys secret\r\n');
});

test('a line that does not come back holds nothing past a rest', () => {
  const echo = new OwnEcho();
  echo.typed(bytes('pass\n'), usual);
  assert.equal(text(echo.shown(bytes('Password: pa'))), 'Password: ');
  assert.equal(text(echo.rested()), 'pa');
  assert.equal(text(echo.shown(bytes('pass\r\n'))), 'pass\r\n');
});

test('a long paste costs by its length', () => {
  const lines = 40_000, paste = 'a line of the paste\n'.repeat(lines), echo = new OwnEcho(), back = bytes(paste.replaceAll('\n', '\r\n'));
  const began = performance.now();
  echo.typed(bytes(paste), usual);
  let shown = 0;
  for (let at = 0; at < back.length; at += 4096) shown += echo.shown(back.subarray(at, at + 4096)).length;
  assert.equal(shown, 0);
  assert.ok(performance.now() - began < 2000);
});
