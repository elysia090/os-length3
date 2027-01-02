// Linux/x64, GNU binutils. From ricebox/sods:
// node test/timing/affine-check.mjs compiler.wasm
// node test/timing/affine-check.mjs --native-only    # scalar oracle vs Linux
import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

const arg = process.argv[2];
assert.ok(arg, 'expected compiler.wasm or --native-only');
assert.equal(process.platform + '/' + process.arch, 'linux/x64');
const nativeOnly = arg === '--native-only';
const {bootDirect} = nativeOnly ? {} : await import('../runtime/branch-dag/direct-owner.mjs');
const module = nativeOnly ? null : await WebAssembly.compile(readFileSync(arg));

// The repository's support.mjs also loads a compiler at import time. Keep
// assembling independent here so --native-only works without a Sods build.
function assemble(source) {
  const cwd = mkdtempSync(join(tmpdir(), 'sods-lap-'));
  try {
    execFileSync('as', ['--64', '-o', 'lap.o'], {cwd, input: source});
    execFileSync('ld', ['-o', 'lap', 'lap.o'], {cwd});
    const symbols = new Map(execFileSync('nm', ['lap'], {cwd, encoding: 'utf8'})
      .trim().split('\n').map(line => {
        const [addr, , name] = line.split(/\s+/);
        return [name, BigInt('0x' + addr)];
      }));
    const native = spawnSync(join(cwd, 'lap'), [], {timeout: 3000});
    assert.ifError(native.error);
    assert.equal(native.status, 37);
    assert.equal(native.stderr.length, 0);
    return {symbols, bytes: readFileSync(join(cwd, 'lap')), output: native.stdout};
  } finally {
    rmSync(cwd, {recursive: true, force: true});
  }
}

const ARITH = 0x8d5n;
const registers = {rax: 0, rcx: 1, rdx: 2, rbx: 3, r8: 8, r9: 9};
const initial = {rax: -3n, rbx: 7n, rdx: -13n, r8: 17n, r9: -1n};
const names = Object.keys(registers);
const warmLaps = 16384;
const block = 4096;

// Scalar oracle. Arithmetic flags are checked even at cuts before the DEC,
// between DEC and JNZ, and immediately after a taken JNZ.
function arithmetic(state, op, dst, src, width = 64) {
  const a = BigInt.asUintN(width, state[dst]);
  const b = src === 1 ? 1n : state[src];
  const raw = op === 'add' ? a + b : a - b;
  const result = BigInt.asUintN(width, raw);
  const sign = 1n << BigInt(width - 1);
  const overflow = (op === 'add' ? ~(a ^ b) : a ^ b) & (a ^ result) & sign;
  let parity = 1n;
  for (let byte = result & 255n; byte; byte &= byte - 1n) parity ^= 1n;
  const carry = op === 'dec' ? state.flags & 1n : BigInt(raw !== result);
  state.flags = carry | parity << 2n | ((a ^ b ^ result) & 16n) |
    (result === 0n ? 64n : 0n) | (result & sign ? 128n : 0n) | (overflow ? 2048n : 0n);
  state[dst] = result;
}

async function check(name, width, body) {
  const length = body.length + 2;
  const laps = length * (block + 1) + 7;
  const count = BigInt(laps) | (width === 32 ? 0x8000000100000000n : 0n);
  const init = Object.entries(initial).map(([r, v]) => `mov $${v},%${r}`);
  const ops = body.map(([op, dst, src]) => `${op} ${src === 1 ? '$1' : '%' + src},%${dst}`);
  ops.push(`dec %${width === 32 ? 'ecx' : 'rcx'}`, 'jnz L0');
  // Re-enter the same compiled header with a fresh full-width counter. A
  // DEC32 must expose its old high half to the first 64-bit source read.
  const {symbols, bytes, output} = assemble(`.global _start
.text
_start:
  mov $2,%r11
  mov $${warmLaps},%ecx
reset:
  ${init.join('\n  ')}
  ${ops.map((op, i) => `L${i}: ${op}`).join('\n  ')}
done:
  pushfq
  dec %r11
  jz report
  pop %r10
  mov $${count},%rcx
  jmp reset
report:
  ${[...names].reverse().map(r => 'push %' + r).join('\n  ')}
  mov $${8 * (names.length + 1)},%edx
  mov %rsp,%rsi
  mov $1,%edi
  mov $1,%eax
  syscall
  mov $37,%edi
  mov $60,%eax
  syscall
`);
  const chunks = [];
  const owner = nativeOnly ? null : bootDirect(module, bytes, (fd, data) => {
    assert.equal(fd, 1);
    chunks.push(Buffer.from(data));
    return data.length;
  }, true);
  if (owner) {
    owner.enableEntry();
    owner.linkedEntries();
    const target = 2 + 2 * init.length + warmLaps * length + 6;
    for (let i = 0; owner.executionUnits() < BigInt(target); i++) {
      assert.ok(i < 32, 'warm-up did not converge');
      const stop = owner.run(target - Number(owner.executionUnits()));
      if (stop.code === 6) assert.ok(await owner.compilePending());
      else assert.equal(stop.code, 0);
    }
    assert.equal(owner.context().pc, symbols.get('L0'));
    assert.equal(owner.context().gpr[1], count);
  }
  const before = owner?.work();
  const entry = owner?.entryWork().retired;
  const state = {rcx: count, flags: 0n};
  for (const [r, v] of Object.entries(initial)) state[r] = BigInt.asUintN(64, v);
  let pc = 0;
  function cut(grant) {
    for (let step = 0; step < grant; step++) {
      if (pc < body.length) arithmetic(state, ...body[pc++]);
      else if (pc === body.length) {
        arithmetic(state, 'dec', 'rcx', 1, width);
        pc++;
      } else {
        assert.equal(pc, length - 1);
        pc = state.rcx ? 0 : length;
      }
    }
    if (!owner) return;
    assert.equal(owner.run(grant).code, 0);
    const ctx = owner.context();
    const at = `${name}, budget=${grant}, phase=${pc}`;
    assert.equal(ctx.pc, symbols.get(pc === length ? 'done' : 'L' + pc), at);
    for (const r of names) assert.equal(ctx.gpr[registers[r]], state[r], at + ' ' + r);
    assert.equal(ctx.rflags & ARITH, state.flags, at + ' flags');
  }
  for (let phase = 0; phase < length; phase++) {
    cut(block * length + phase);
    cut(length - phase); // resume through the short suffix
  }
  cut(7 * length);
  assert.equal(pc, length);
  assert.equal(output.length, 8 * (names.length + 1));
  names.forEach((r, i) => assert.equal(output.readBigUInt64LE(8 * i), state[r], name + ' ' + r));
  assert.equal(output.readBigUInt64LE(8 * names.length) & ARITH, state.flags, name + ' flags');
  if (owner) {
    const after = owner.work();
    assert.equal(after.compiledRetired - before.compiledRetired + owner.entryWork().retired - entry,
      BigInt(laps * length), name + ' accelerated retirements');
    for (const key of ['units', 'retired'])
      assert.equal(after[key] - before[key], BigInt(laps * length), name + ' ' + key);
    let stop;
    for (let i = 0; i < 20; i++) {
      stop = owner.run(1024);
      if (stop.code === 1) break;
      if (stop.code === 6) assert.ok(await owner.compilePending());
      else assert.equal(stop.code, 0);
    }
    assert.equal(stop.code, 1);
    assert.equal(stop.exit, 37);
    assert.deepEqual(Buffer.concat(chunks), output);
  }
  console.log(`${name}: ${length} phases, ${laps * length} instructions, ${owner ? 'Sods + ' : ''}native + scalar OK`);
}

await check('counter32-high', 32, [['add', 'rax', 'rcx']]);
await check('counter64', 64, [['add', 'rax', 'rbx'], ['sub', 'rbx', 'rcx']]);
const chain = [['add', 'rax', 'rbx'], ['add', 'rbx', 'rdx'], ['add', 'rdx', 'r8']];
// Five simultaneous outputs, two length-three chains sharing RDX. D^4 = 0.
await check('triangular5', 64, [...chain.slice(0, 2),
  ['add', 'r9', 'r8'], ['add', 'r8', 'rdx'], ['sub', 'rdx', 1]]);
await check('dense4', 64, [...chain, ['add', 'r8', 'rax']]);
