import assert from 'node:assert/strict';
import test from 'node:test';

import {assemble, instantiate, module} from './runtime/support.mjs';

const invoke = `
  movabs $0x100000001,%rdi
  lea v(%rip),%rsi
  movabs $0x100000004,%rdx
  mov $20,%eax
  syscall
after:
  mov $37,%edi
  mov $60,%eax
  syscall
.data
v: .quad a,4093,0,0,b,3,c,5
a: .fill 4093,1,0x61
b: .ascii "123"
c: .ascii "tail!"`;

test('a vector offer spanning two pipe chunks retires once, including on short and negative replies', async () => {
  const f = await assemble(invoke);
  assert.equal(f.native.status, 37);
  const expected = Buffer.concat([Buffer.alloc(4093, 0x61), Buffer.from('123tail!')]);
  assert.deepEqual(f.native.stdout, expected);
  for (const [replies, result] of [
    [[4096, 5], 4101], [[4096, 4], 4100], [[4096, 0], 4096],
    [[4096, -32], 4096], [[4095], 4095], [[0], 0], [[-2147483648], -2147483648],
  ]) {
    const seen = [];
    const owner = instantiate(module, (fd, bytes) => {
      assert.equal(fd, 1);
      seen.push(bytes);
      return replies[seen.length - 1];
    });
    owner.load(f.bytes);
    assert.equal(owner.run(4).code, 0);
    assert.equal(owner.work().retired, 4n);
    assert.equal(seen.length, 0);
    const stop = owner.run(8192, true);
    assert.equal(stop.code, 0);
    assert.equal(stop.pc, f.symbols.get('after'));
    assert.equal(owner.register(0), BigInt.asUintN(64, BigInt(result)));
    assert.equal(owner.work().retired, 5n);
    assert.equal(owner.work().units, 5n);
    assert.equal(owner.run(8192).exit, 37);
    assert.deepEqual(seen.map(bytes => bytes.length), replies.length === 1 ? [4096] : [4096, 5]);
    assert.deepEqual(Buffer.concat(seen), expected.subarray(0, replies.length === 1 ? 4096 : 4101));
  }
});

test('vector import checks ssize_t before bases; empty vectors do not call the pipe', async () => {
  const f = await assemble(`
    mov $1,%edi
    mov $20,%eax
    lea invalid(%rip),%rsi
    mov $2,%edx
    syscall
    mov %rax,report(%rip)
    mov $20,%eax
    lea empty(%rip),%rsi
    syscall
    mov %rax,report+8(%rip)
    mov $20,%eax
    movabs $0x100000000,%rdx
    mov $-1,%rsi
    syscall
    mov %rax,report+16(%rip)
    mov $1,%eax
    mov $2,%edi
    lea report(%rip),%rsi
    mov $24,%edx
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall
.data
invalid: .quad -1,0,0,0x8000000000000000
empty: .quad 0,0,0x7ffffffff000,0
report: .space 24`);
  assert.equal(f.native.status, 37);
  assert.equal(f.native.stdout.length, 0);
  assert.equal(f.native.stderr.length, 24);
  assert.deepEqual([0, 8, 16].map(i => f.native.stderr.readBigInt64LE(i)), [-22n, 0n, 0n]);
  const seen = [];
  const owner = instantiate(module, (fd, bytes) => {
    seen.push([fd, Buffer.from(bytes)]);
    return bytes.length;
  });
  owner.load(f.bytes);
  assert.equal(owner.run(8192).exit, 37);
  assert.deepEqual(seen, [[2, f.native.stderr]]);
});
