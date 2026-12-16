import assert from 'node:assert/strict';
import {chmod, mkdtemp, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';

import {assemble, equivalent, instantiate, module, report16} from './support.ts';

test('zero-length write still validates the user address range', async () => {
  const input = await assemble(`mov $1,%eax
mov $1,%edi
mov $-1,%rsi
xor %edx,%edx
syscall
mov %eax,%edi
mov $60,%eax
syscall`);
  const r = instantiate(module, (_, b) => b.length);
  r.load(input.bytes);
  assert.equal(r.run(100).exit, input.native.status);
});

test('TLS base roundtrip and FS-relative byte access match native', async () => {
  await equivalent(`sub $32,%rsp
mov $0x12345678,%eax
mov %rax,(%rsp)
mov $158,%eax
mov $0x1002,%edi
mov %rsp,%rsi
syscall
mov %fs:0,%rbx
mov $158,%eax
mov $0x1003,%edi
lea 8(%rsp),%rsi
syscall
mov 8(%rsp),%rax
sub %rsp,%rax
${report16}`);
});

test('static PIE receives argc, argv and page-size auxv without host relocation', async () => {
  const input = await assemble(
      `mov (%rsp),%r12
lea 16(%rsp,%r12,8),%rsi
env: lodsq
test %rax,%rax
jnz env
aux: lodsq
mov %rax,%rcx
lodsq
cmp $6,%ecx
jne aux
mov %rax,%rbx
mov %r12,%rax
${report16}`,
      true);
  const output: Buffer[] = [];
  const r = instantiate(module, (_, b) => {
    output.push(Buffer.from(b));
    return b.length;
  });
  r.load(input.bytes);
  const stop = r.run(8192);
  assert.equal(stop.exit, 37);
  assert.deepEqual(Buffer.concat(output), input.native.stdout);
});

test(
    'explicit input grant is read through guest descriptors without host path lookup',
    async () => {
      const input = await assemble(`lea path(%rip),%rdi
xor %esi,%esi
mov $2,%eax
syscall
mov %eax,%edi
sub $16,%rsp
mov %rsp,%rsi
mov $16,%edx
xor %eax,%eax
syscall
mov %eax,%edx
mov $1,%edi
mov $1,%eax
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
path: .asciz "/input/data"`);
      const output: Buffer[] = [];
      const r = instantiate(module, (_, b) => {
        output.push(Buffer.from(b));
        return b.length;
      });
      r.load(input.bytes);
      r.grant('/input', 0o40755);
      r.grant('/input/data', 0o100644, new TextEncoder().encode('input-bytes'));
      assert.equal(r.run(8192).exit, 37);
      assert.equal(Buffer.concat(output).toString(), 'input-bytes');
    });

test('uname reports the declared Linux machine interface', async () => {
  await equivalent(
      `sub $400,%rsp
mov %rsp,%rdi
mov $63,%eax
syscall
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $5,%edx
syscall
lea 260(%rsp),%rsi
mov $6,%edx
mov $1,%eax
syscall
mov $60,%eax
mov $37,%edi
syscall`,
      [1, 8192]);
});

test('working directory and getcwd length/error results match Linux', async () => {
  await equivalent(
      `sub $32,%rsp
lea root(%rip),%rdi
mov $80,%eax
syscall
mov %rsp,%rdi
mov $1,%esi
mov $79,%eax
syscall
mov %rax,8(%rsp)
xor %esi,%esi
mov $79,%eax
syscall
mov %rax,16(%rsp)
mov $8,%esi
mov $79,%eax
syscall
mov %rax,24(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $2,%edx
syscall
lea 8(%rsp),%rsi
mov $24,%edx
mov $1,%eax
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
root: .asciz "/"`,
      [1, 8192]);
});

test('descriptor duplicates restore output channels like native Linux', async () => {
  const input = await assemble(`mov $1,%edi
mov $32,%eax
syscall
mov %eax,%r12d
mov $2,%edi
mov $1,%esi
mov $33,%eax
syscall
mov $1,%eax
mov $1,%edi
lea err(%rip),%rsi
mov $5,%edx
syscall
mov %r12d,%edi
mov $1,%esi
mov $33,%eax
syscall
mov %r12d,%edi
mov $3,%eax
syscall
mov $1,%eax
mov $1,%edi
lea out(%rip),%rsi
mov $5,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
err: .ascii "error"
out: .ascii "after"`);
  for (const budget of [1, 8192]) {
    const output: [Buffer[],Buffer[]] = [[], []];
    const r = instantiate(module, (fd, b) => {
      assert(fd===1 || fd===2);
      output[fd===1?0:1].push(Buffer.from(b));
      return b.length;
    });
    r.load(input.bytes);
    let stop;
    do {
      stop = r.run(budget);
    } while (stop.code === 0);
    assert.equal(stop.exit, input.native.status);
    assert.deepEqual(Buffer.concat(output[0]), input.native.stdout);
    assert.deepEqual(Buffer.concat(output[1]), input.native.stderr);
  }
});

test(
    'path and descriptor stat expose real granted bytes and native layout fields', async () => {
      const dir = await mkdtemp(join(tmpdir(), 'sods-stat-'));
      const path = join(dir, 'data');
      try {
        await writeFile(path, 'metadata-bytes');
        await chmod(path, 0o640);
        const input = await assemble(`sub $192,%rsp
lea name(%rip),%rdi
mov %rsp,%rsi
mov $4,%eax
syscall
mov 24(%rsp),%eax
mov %eax,144(%rsp)
mov 48(%rsp),%rax
mov %rax,152(%rsp)
lea name(%rip),%rdi
xor %esi,%esi
mov $2,%eax
syscall
mov %eax,%r12d
mov %eax,%edi
mov %rsp,%rsi
mov $5,%eax
syscall
mov 24(%rsp),%eax
mov %eax,160(%rsp)
mov 48(%rsp),%rax
mov %rax,168(%rsp)
mov %r12d,%edi
xor %esi,%esi
mov $2,%edx
mov $8,%eax
syscall
mov %rax,176(%rsp)
mov $1,%eax
mov $1,%edi
lea 144(%rsp),%rsi
mov $4,%edx
syscall
mov $1,%eax
lea 152(%rsp),%rsi
mov $8,%edx
syscall
mov $1,%eax
lea 160(%rsp),%rsi
mov $4,%edx
syscall
mov $1,%eax
lea 168(%rsp),%rsi
mov $16,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
name: .asciz "${path}"`);
        const output: Buffer[] = [];
        const runner = instantiate(module, (_, bytes) => {
          output.push(Buffer.from(bytes));
          return bytes.length;
        });
        runner.load(input.bytes);
        let prefix = '';
        for (const part of dir.split('/').filter(Boolean)) {
          prefix += '/' + part;
          runner.grant(prefix, 0o40755);
        }
        runner.grant(path, 0o100640, new TextEncoder().encode('metadata-bytes'));
        assert.equal(runner.run(8192).exit, input.native.status);
        assert.deepEqual(Buffer.concat(output), input.native.stdout);
      } finally {
        await rm(dir, {recursive: true, force: true});
      }
    });

test('faccessat2 resolves ordinary absolute and current-directory paths', async () => {
  await equivalent(
      `sub $16,%rsp
mov $-100,%edi
lea root(%rip),%rsi
mov $4,%edx
xor %r10d,%r10d
mov $439,%eax
syscall
mov %rax,(%rsp)
mov $80,%eax
lea root(%rip),%rdi
syscall
mov $-100,%edi
lea dot(%rip),%rsi
mov $1,%edx
mov $0x200,%r10d
mov $439,%eax
syscall
mov %rax,8(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $16,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
root: .asciz "/"
dot: .asciz "."`,
      [1, 8192]);
});

test('vectored output preserves bytes, stream and returned count', async () => {
  await equivalent(
      `sub $64,%rsp
lea one(%rip),%rax
mov %rax,(%rsp)
movq $3,8(%rsp)
lea two(%rip),%rax
mov %rax,16(%rsp)
movq $0,24(%rsp)
mov %rax,32(%rsp)
movq $3,40(%rsp)
mov $20,%eax
mov $1,%edi
mov %rsp,%rsi
mov $3,%edx
syscall
mov %rax,48(%rsp)
mov $1,%eax
mov $1,%edi
lea 48(%rsp),%rsi
mov $8,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
one: .ascii "abc"
two: .ascii "def"`,
      [1, 8192]);
});


test('empty-path stat and access resolve AT_FDCWD to the current directory', async () => {
  await equivalent(
      `sub $176,%rsp
lea root(%rip),%rdi
mov $80,%eax
syscall
mov $-100,%edi
lea empty(%rip),%rsi
mov %rsp,%rdx
mov $0x1000,%r10d
mov $262,%eax
syscall
mov %rax,144(%rsp)
mov 24(%rsp),%eax
and $0xf000,%eax
mov %rax,152(%rsp)
mov $-100,%edi
lea empty(%rip),%rsi
mov $4,%edx
mov $0x1000,%r10d
mov $439,%eax
syscall
mov %rax,160(%rsp)
mov $1,%eax
mov $1,%edi
lea 144(%rsp),%rsi
mov $24,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
root: .asciz "/"
empty: .asciz ""`,
      [1, 8192]);
});

test(
    'unsupported mapping effects refuse explicitly instead of mapping with changed semantics',
    async () => {
      // These are distinct Linux options, not bad pointers or adversarial programs.
      // The current userspace profile deliberately implements none of their effects.
      for (const flag of [0x1, 0x100, 0x2000, 0x4000, 0x8000, 0x100000, 0x40000]) {
        const input = await assemble(
            `mov $9,%eax
xor %edi,%edi
mov $4096,%esi
mov $3,%edx
mov $${0x22 | flag},%r10d
mov $-1,%r8d
xor %r9d,%r9d
syscall
mov $60,%eax
mov $0,%edi
syscall`,
            false, false);
        const runner = instantiate(module, () => {
          throw new Error('no output expected');
        });
        runner.load(input.bytes);
        const stop = runner.run(8192);
        assert.equal(stop.code, 3);
        assert.equal(stop.exit, null);
        assert.equal(runner.work().retired, 7n);
      }
    });

test(
    'empty-path access applies stream permissions rather than input-namespace read-only state',
    async () => {
      await equivalent(
          `sub $16,%rsp
mov $1,%edi
lea empty(%rip),%rsi
mov $2,%edx
mov $0x1000,%r10d
mov $439,%eax
syscall
mov %rax,(%rsp)
mov $2,%edi
lea empty(%rip),%rsi
mov $2,%edx
mov $0x1000,%r10d
mov $439,%eax
syscall
mov %rax,8(%rsp)
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $16,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
empty: .asciz ""`,
          [1, 8192]);
    });

test('Linux syscall and descriptor selectors use their declared 32-bit widths',async()=>{
  await equivalent(`movabs $0x100000001,%rax
movabs $0xdeadbeef00000001,%rdi
lea message(%rip),%rsi
mov $4,%edx
syscall
cmp $4,%rax
jne bad
movabs $0x100000003,%rax
movabs $0xfeedfaceffffffff,%rdi
syscall
cmp $-9,%rax
jne bad
movabs $0x10000003c,%rax
movabs $0x100000025,%rdi
syscall
bad:mov $60,%eax
mov $99,%edi
syscall
.section .rodata
message:.byte 87,0,255,10`);
});
