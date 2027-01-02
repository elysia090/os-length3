import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/sdk/index.ts';

import {assemble, equivalent, instantiate, module, report16} from './support.ts';

test('INC and DEC preserve carry at every stop', async () => {
  const input = await assemble(`stc
mov $0,%eax
inc %eax
dec %eax
mov $60,%eax
mov $37,%edi
syscall`);
  const r = instantiate(module, (_, b) => b.length);
  r.load(input.bytes);
  for (let i = 0; i < 4; i++) {
    assert.equal(r.run(1).code, 0);
    assert.equal(r.run(0).flags & 1n, 1n);
  }
  assert.equal(r.run(100).exit, 37);
});

test('integer updates agree with Linux on defined flags and untouched bytes', async () => {
  const ops = ['add', 'adc', 'sub', 'sbb', 'cmp', 'and', 'or', 'xor', 'test', 'inc', 'dec', 'neg', 'not'];
  let code = 'lea answer(%rip),%rsi\nmov $4,%ecx\nmov $1,%edx\n';
  let count = 0;
  for (const [suffix, reg, src, bits] of [
    ['b', '%ah', '%dl', 8], ['w', '%ax', '%dx', 16],
    ['l', '%eax', '%edx', 32], ['q', '%rax', '%rdx', 64],
  ] as const) {
    const sign = 1n << BigInt(bits - 1);
    for (const op of ops) {
      const binary = !['inc', 'dec', 'neg', 'not'].includes(op);
      const mask = ['and', 'or', 'xor', 'test'].includes(op) ? 0x8c5 : 0x8d5;
      for (const carry of ['stc', 'clc']) {
        for (const dst of [reg, '-13(%rsi,%rcx,4)']) {
          for (const v of [0n, 15n, sign - 1n, sign, 2n * sign - 1n]) {
            // AH lives in bits 8..15. Fill all surrounding bytes independently.
            const shift = dst === '%ah' ? 8n : 0n;
            const input = (0x123456789abcdef0n & ~((2n * sign - 1n) << shift)) | (v << shift);
            code += `mov $0x${input.toString(16)},%rax
mov %rax,3(%rsi)
cmp $5,%ecx
${carry}
${op}${suffix} ${binary ? src + ',' : ''}${dst}
pushfq
pop %rbx
and $${mask},%ebx
mov %rax,11(%rsi)
mov %ebx,19(%rsi)
add $24,%rsi
`;
            count++;
          }
        }
      }
    }
  }
  await equivalent(code + `
mov $1,%eax
mov $1,%edi
lea answer(%rip),%rsi
mov $${count * 24},%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.bss
answer: .skip ${count * 24}`, [1, 257, 65537]);
});

test('REX.B accumulator exchange and 16-bit stack operations match native', async () => {
  const input = await assemble(`mov $0x1122334455667788,%rax
mov $0x8877665544332211,%r8
.byte 0x41,0x90
push %ax
mov $0xaabbccddeeff0000,%rbx
pop %bx
sub $16,%rsp
mov %rax,(%rsp)
mov %rbx,8(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $16,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`);
  const out: Buffer[] = [];
  const r = instantiate(module, (_, b) => {
    out.push(Buffer.from(b));
    return b.length
  });
  r.load(input.bytes);
  assert.equal(r.run(100).exit, 37);
  assert.deepEqual(Buffer.concat(out), input.native.stdout);
});

test('address override uses next EIP rather than absolute displacement', async () => {
  const input = await assemble(`.byte 0x67,0x8b,0x05
.long datum-.-4
mov %eax,%edi
mov $60,%eax
syscall
.section .rodata
datum: .long 37`);
  const r = instantiate(module, (_, b) => b.length);
  r.load(input.bytes);
  assert.equal(r.run(100).exit, input.native.status);
});

test('word immediate and memory stack operands keep two-byte width', async () => {
  const input = await assemble(`pushw $0x1234
pop %ax
mov %ax,value(%rip)
pushw value(%rip)
pop %bx
mov %bx,%di
mov $60,%eax
syscall
.data
value: .word 0`);
  const r = instantiate(module, (_, b) => b.length);
  r.load(input.bytes);
  assert.equal(r.run(100).exit, input.native.status);
});

test('scalar shifts and rotations match defined native flags and values', async () => {
  let code = `sub $4096,%rsp
mov %rsp,%r12
`;
  let count = 0;
  for (const [reg, bits] of [['al', 8], ['ax', 16], ['eax', 32], ['rax',64]] as const)
    for (const op of ['shl', 'shr', 'sar', 'rol', 'ror'])
      for (const n of [0, 1, bits - 1, bits, bits + 1]) {
        const masked = n & (bits === 64 ? 63 : 31);
        let mask = 0x8c5;
        if (masked !== 1) mask &= ~0x800;
        if (masked >= bits && ['shl', 'shr'].includes(op)) mask &= ~1;
        if (['rol', 'ror'].includes(op)) {
          if (masked !== 1) mask &= ~0x800;
        }
        code += `mov $0x87654321fedcba98,%rax
xor %ebx,%ebx
stc
${op} $${n},%${reg}
pushfq
pop %rbx
and $${mask},%ebx
mov %rax,${count * 16}(%r12)
mov %rbx,${count * 16 + 8}(%r12)
`;
        count++;
      }
  code += `mov $1,%eax
mov $1,%edi
mov %r12,%rsi
mov $${count * 16},%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
  await equivalent(code, [1, 8192]);
});

test('indexed shifts and double shifts preserve adjacent bytes and defined flags', async () => {
  for (const op of ['shlw $1,', 'shrl $1,', 'sarq $1,', 'shldl $1,%edx,', 'shrdq $1,%rdx,']) {
    await equivalent(`
      sub $32,%rsp
      mov $0x81f2d3c4b5a697e8,%rax
      mov %rax,3(%rsp)
      mov $0x123456789abcdef1,%rdx
      mov $4,%ecx
      ${op}-13(%rsp,%rcx,4)
      pushfq
      pop %rbx
      and $0x8c5,%ebx
      mov 3(%rsp),%rax
      ${report16}`, [1, 5, 8192]);
  }
});

test('sign extension, conditional selection, multiply and divide match native', async () => {
  await equivalent(
      `mov $-123456,%eax
cltq
cqto
mov $17,%ebx
idiv %rbx
mov %rdx,%rbx
${report16}`,
      [1, 8192]);
  await equivalent(`mov $0x12345678,%eax
mov $0x1122,%edx
mov $65537,%ebx
div %rbx
mov %rdx,%rbx
${report16}`);
  await equivalent(`mov $0xfedcba98,%eax
imul $-13,%rax,%r8
mov $0x987654321,%rbx
imul %rbx,%r8
mov %r8,%rax
pushfq
pop %rbx
and $0x801,%ebx
${report16}`);
  await equivalent(`mov $-11,%eax
mov $-37,%ebx
clc
cmp %eax,%ebx
cmovl %eax,%ebx
setg %ah
movsx %ah,%eax
cltq
${report16}`);
});

test(
    'REP string operations preserve contents and resume within a repeated instruction',
    async () => {
      await equivalent(
          `sub $64,%rsp
mov %rsp,%rdi
mov $0x1020304050607080,%rax
mov $4,%ecx
rep stosq
mov %rsp,%rsi
lea 32(%rsp),%rdi
mov $4,%ecx
rep movsq
mov %rsp,%rdi
mov $8,%ecx
repe scasq
pushfq
pop %rbx
and $0x8d5,%ebx
mov %rcx,%rax
${report16}`,
          [1, 3, 8192]);
      await equivalent(
          `sub $32,%rsp
lea 24(%rsp),%rdi
mov $0x123456789abcdef0,%rax
mov $4,%ecx
std
rep stosq
cld
mov (%rsp),%rax
mov 24(%rsp),%rbx
${report16}`,
          [1, 8192]);
    });

test('LEA computes offsets without adding the segment base', async () => {
  await equivalent(
      `sub $32,%rsp
mov $158,%eax
mov $0x1002,%edi
mov %rsp,%rsi
syscall
mov $7,%ebx
lea %fs:8(%rbx),%rax
${report16}`,
      [1, 8192]);
});

test('double shifts match native defined results and flags in all operand widths', async () => {
  let code = `sub $4096,%rsp
mov %rsp,%r12
`,
      count = 0;
  for (const [dst, src, bits] of [['ax', 'bx', 16], ['eax', 'ebx', 32], ['rax','rbx',64]] as const)
    for (const op of ['shld', 'shrd'])
      for (const n of [0, 1, 2, bits - 1, bits])
        for (const indirect of [false, true]) {
          const masked = n & (bits === 64 ? 63 : 31), mask = masked === 1 ? 0x8c5 : 0xc5;
          code += `mov $0x87654321fedcba98,%rax
mov $0x0f1e2d3c4b5a6978,%rbx
mov $${n},%ecx
xor %edx,%edx
stc
${op} ${indirect ? '%cl' : '$' + n},%${src},%${dst}
pushfq
pop %rdx
and $${mask},%edx
mov %rax,${count * 16}(%r12)
mov %rdx,${count * 16 + 8}(%r12)
`;
          count++;
        }
  code += `mov $1,%eax
mov $1,%edi
mov %r12,%rsi
mov $${count * 16},%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
  await equivalent(code, [1, 8192]);
});

test('bit scan returns the defined index and zero flag across widths', async () => {
  let code = `sub $4096,%rsp
mov %rsp,%r12
`,
      count = 0;
  for (const [src, dst, bits] of [['ax', 'bx', 16], ['eax', 'ebx', 32], ['rax','rbx',64]] as const)
    for (const op of ['bsf', 'bsr'])
      for (const value of [1n, 16n, 1n << BigInt(bits - 1), (1n << BigInt(bits)) - 1n]) {
        code += `mov $${value},%rax
mov $0xabcdef0011223344,%rbx
${op} %${src},%${dst}
pushfq
pop %rdx
and $64,%edx
mov %rbx,${count * 16}(%r12)
mov %rdx,${count * 16 + 8}(%r12)
`;
        count++;
      }
  code += `xor %eax,%eax
bsf %rax,%rbx
pushfq
pop %rdx
and $64,%edx
mov %rdx,${count * 16}(%r12)
mov $1,%eax
mov $1,%edi
mov %r12,%rsi
mov $${count * 16 + 8},%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
  await equivalent(code, [1, 8192]);
});

test('bit test and update honor register width and signed memory bit offsets', async () => {
  let code = `sub $8192,%rsp
mov %rsp,%r12
mov %rsp,%rdi
xor %eax,%eax
mov $1024,%ecx
rep stosq
`;
  let count = 0;
  for (const [reg, ix, suffix, bits] of [
           ['ax', 'cx', 'w', 16], ['eax', 'ecx', 'l', 32], ['rax','rcx','q',64]] as const) {
    for (const op of ['bt', 'bts', 'btr', 'btc']) {
      for (const bit of [0, 1, bits - 1, bits, bits + 1]) {
        code += `mov $0x87654321fedcba98,%rax
mov $${bit},%ecx
${op} %${ix},%${reg}
pushfq
pop %rbx
and $1,%ebx
mov %rax,${count * 32}(%r12)
mov %rbx,${count * 32 + 8}(%r12)
`;
        count++;
      }
      for (const bit of [-bits - 1, -1, 0, bits - 1, bits + 1]) {
        code += `mov $0x123456789abcdef0,%rax
mov %rax,7000(%r12)
mov %rax,7008(%r12)
mov %rax,7016(%r12)
lea 7008(%r12),%rsi
mov $${bit},%rcx
${op}${suffix} %${ix},(%rsi)
pushfq
pop %rbx
and $1,%ebx
mov %rbx,${count * 32}(%r12)
mov 7000(%r12),%rax
mov %rax,${count * 32 + 8}(%r12)
mov 7008(%r12),%rax
mov %rax,${count * 32 + 16}(%r12)
mov 7016(%r12),%rax
mov %rax,${count * 32 + 24}(%r12)
`;
        count++;
      }
    }
  }
  code += `mov $1,%eax
mov $1,%edi
mov %r12,%rsi
mov $${count * 32},%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
  await equivalent(code, [1, 8192]);
});

test('zero-source bit scans keep the selected lane and set ZF', async () => {
  const old = 0xdead256abeef1234n;
  const forms = [['ax', 'bx', old], ['eax', 'ebx', old & 0xffffffffn], ['rax','rbx',old]] as const;
  const results: bigint[] = [];
  const rows: string[] = [];
  for (const op of ['bsf', 'bsr']) {
    for (const [src, dst, expected] of forms) {
      const at = rows.length * 16;
      rows.push(`xor %eax,%eax; movabs $${old},%rbx; ${op} %${src},%${dst}
        mov %rbx,${at}(%rsp); sete %cl; movzbl %cl,%ecx; mov %rcx,${at + 8}(%rsp)`);
      results.push(expected);
    }
  }
  const size = rows.length * 16;
  const input = await assemble(`sub $${size},%rsp
${rows.join('\n')}
mov $1,%eax; mov $1,%edi; mov %rsp,%rsi; mov $${size},%edx; syscall
mov $60,%eax; mov $37,%edi; syscall`);
  const chunks: Buffer[] = [];
  const runElf = await openDirect(module);
  const status = await runElf(input.bytes, (fd, chunk) => {
    assert.equal(fd, 1);
    chunks.push(Buffer.from(chunk));
    return chunk.length;
  });
  assert.equal(status, 37);
  assert.equal(input.native.status, 37);
  const out = Buffer.concat(chunks);
  assert.equal(out.length, size);
  for (const [i, expected] of results.entries()) {
    assert.equal(out.readBigUInt64LE(i * 16), expected);
    // Linux defines ZF on zero, not the destination lane.
    assert.equal(input.native.stdout.readBigUInt64LE(i * 16 + 8), 1n);
    assert.equal(out.readBigUInt64LE(i * 16 + 8), 1n);
  }
});
