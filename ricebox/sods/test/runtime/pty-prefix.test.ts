import assert from 'node:assert/strict';
import {test} from 'node:test';
import {Kernel, Process} from '../../runtime/linux/process.ts';
import {E} from '../../runtime/linux/fs.ts';

const IN = 0x1000, OUT = 0x20000, ATTR = 0x800, POLL = 0x900, PATH = 0xa00;
const enc = new TextEncoder(), dec = new TextDecoder();
const call = (p: Process, nr: number, ...args: number[]) =>
  Number(p.syscall(BigInt(nr), ...([...args, 0, 0, 0, 0, 0, 0].slice(0, 6).map(BigInt) as [bigint, bigint, bigint, bigint, bigint, bigint])));

function terminal(shared = false) {
  const k = new Kernel({console: {write() {}, read: () => null}});
  const p = new Process(k, null);
  p.memory = Object.assign(new WebAssembly.Memory({initial: 3, maximum: 3, shared}),
    {users: 1, written: [], keeps: false, imageOf: null});
  p.bytes.set(enc.encode('/dev/ptmx\0'), PATH);
  const flags = 2 | 0x100 | 0x800; // O_RDWR | O_NOCTTY | O_NONBLOCK
  const master = call(p, 2, PATH, flags, 0);
  assert.ok(master >= 0);
  assert.equal(call(p, 16, master, 0x40045431, ATTR), 0);
  const slave = call(p, 16, master, 0x5441, flags);
  assert.ok(slave >= 0);
  const tio = (raw = false, min = 1, eol = 0) => {
    assert.equal(call(p, 16, slave, 0x5401, ATTR), 0);
    if (raw) {
      p.view.setUint32(ATTR, 0, true);
      p.view.setUint32(ATTR + 4, 0, true);
      p.view.setUint32(ATTR + 12, 0, true);
    } else p.view.setUint32(ATTR + 12, (p.view.getUint32(ATTR + 12, true) | 2) & ~(8 | 64), true);
    p.bytes[ATTR + 17 + 6] = min;
    p.bytes[ATTR + 17 + 11] = eol;
    assert.equal(call(p, 16, slave, 0x5402, ATTR), 0);
  };
  const read = (fd: number, n: number) => call(p, 0, fd, OUT, n);
  const write = (fd: number, input: string | Uint8Array) => {
    const bytes = typeof input === 'string' ? enc.encode(input) : input;
    p.bytes.set(bytes, IN);
    return call(p, 1, fd, IN, bytes.length);
  };
  const text = (n: number) => dec.decode(p.bytes.subarray(OUT, OUT + n));
  const flagsNow = (fd: number, mask: number): number => {
    p.view.setInt32(POLL, fd, true);
    p.view.setInt16(POLL + 4, mask, true);
    call(p, 7, POLL, 1, 0);
    return p.view.getInt16(POLL + 6, true);
  };
  return {p, master, slave, tio, read, write, text, flagsNow};
}

for (const shared of [false, true]) test(`large canonical reads copy only their prefix, shared=${shared}`, () => {
  const {p, master, slave, tio, read, write, text, flagsNow} = terminal(shared);
  tio();
  assert.equal(write(master, 'x\n'.repeat(1024)), 2048);
  assert.equal(flagsNow(slave, 1), 1);
  const originalSet = Uint8Array.prototype.set, originalSlice = Uint8Array.prototype.slice;
  let scratch = 0, output = 0;
  Uint8Array.prototype.set = function(src, at) {
    if (this === p.bytes) output += src.length; else scratch += src.length;
    originalSet.call(this, src, at);
  };
  Uint8Array.prototype.slice = function(start, end) {
    const out = originalSlice.call(this, start, end);
    scratch += out.length;
    return out;
  };
  try {
    for (let i = 0; i < 1024; i++) {
      assert.equal(read(slave, 4096), 2);
      assert.equal(text(2), 'x\n');
    }
  } finally {
    Uint8Array.prototype.set = originalSet;
    Uint8Array.prototype.slice = originalSlice;
  }
  assert.deepEqual([output, scratch], [2048, 0]);
  assert.equal(flagsNow(slave, 1), 0);
  assert.equal(read(slave, 4096), -E.AGAIN);
});

test('canonical split and append across block boundaries preserve editing, VEOL and sequential VEOF', () => {
  const {master, slave, tio, read, write, text, flagsNow} = terminal();
  tio(false, 1, 64);
  const prefix = 'x\n'.repeat(31), edited = 'abc\x7fd@';
  assert.equal(write(master, prefix + edited), prefix.length + edited.length);
  for (let i = 0; i < 31; i++) {
    assert.equal(read(slave, 400), 2); assert.equal(text(2), 'x\n');
  }
  assert.equal(read(slave, 2), 2); assert.equal(text(2), 'ab');
  assert.equal(write(master, 'p\n'.repeat(70)), 140);
  assert.equal(read(slave, 400), 2); assert.equal(text(2), 'd@');
  for (let i = 0; i < 70; i++) {
    assert.equal(read(slave, 400), 2); assert.equal(text(2), 'p\n');
  }
  assert.equal(write(master, 'abc\x15z\x04'), 6);
  assert.equal(flagsNow(slave, 1), 1);
  assert.equal(read(slave, 400), 1); assert.equal(text(1), 'z');
  assert.equal(write(master, '\x04'), 1);
  assert.equal(flagsNow(slave, 1), 1);
  assert.equal(read(slave, 400), 0);
  assert.equal(read(slave, 400), -E.AGAIN);
  assert.equal(flagsNow(slave, 1), 0);
});

test('raw VMIN, backpressure, queued output, flush and close preserve readiness', () => {
  const {p, master, slave, tio, read, write, text, flagsNow} = terminal();
  tio(true, 3);
  assert.equal(write(master, 'a\n'), 2);
  assert.equal(flagsNow(slave, 1), 0);
  assert.equal(read(slave, 8), -E.AGAIN);
  assert.equal(write(master, '@x'), 2);
  assert.equal(read(slave, 3), 3); assert.equal(text(3), 'a\n@');
  assert.equal(read(slave, 1), 1); assert.equal(text(1), 'x');

  const burst = new Uint8Array(65537).fill(41);
  assert.equal(write(master, burst), burst.length);
  assert.equal(flagsNow(master, 4), 0);
  assert.equal(write(master, 'c'), -E.AGAIN);
  assert.equal(read(slave, 1), 1);
  assert.equal(flagsNow(master, 4), 4);
  assert.equal(write(master, 'c'), 1);
  assert.equal(call(p, 16, slave, 0x540b, 0), 0);
  assert.equal(read(slave, 16), -E.AGAIN);

  for (let i = 0; i < 70; i++) assert.equal(write(slave, 'abc'), 3);
  assert.equal(read(master, 125), 125); assert.equal(text(125), 'abc'.repeat(41) + 'ab');
  assert.equal(call(p, 3, slave), 0);
  assert.equal(flagsNow(master, 1) & 0x11, 0x11);
  assert.equal(read(master, 100), 85); assert.equal(text(85), 'c' + 'abc'.repeat(28));
  assert.equal(read(master, 1), -E.IO);
});
