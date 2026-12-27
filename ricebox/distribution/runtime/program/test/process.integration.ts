// Programs run on lent files (../process.ts) and on Linux, and compared.
//   SODS_WASM names the compiler, or it is the one built in Sods' folder. CC names a C compiler for x86-64 Linux.
import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import {closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {after, test} from 'node:test';
import {openUserspace, startUserspace} from '../../../../sods/src/sdk/userspace.ts';
import {Description, E, FdTable, File, O} from '../files.ts';
import {runProgram} from '../process.ts';

interface Program { elf: Uint8Array; file: string }
const work = mkdtempSync(join(tmpdir(), 'program-'));
after(() => rmSync(work, {recursive: true, force: true}));
const translate = await openUserspace(readFileSync(process.env.SODS_WASM ?? new URL('../../../../sods/compiler.wasm', import.meta.url)));
let made = 0;
function assemble(text: string, data = ''): Program {
  const file = join(work, `program-${made++}`), source = file + '.S';
  writeFileSync(source, `.globl _start\n.text\n_start:\n${text}\n${data}\n.section .note.GNU-stack,"",@progbits\n`);
  execFileSync(process.env.CC ?? 'cc', ['-nostdlib', '-static', '-no-pie', '-Wl,--build-id=none', '-o', file, source]);
  return {file, elf: readFileSync(file)};
}
const lent = (input: string | Uint8Array, output: string | Uint8Array, how: number = O.WRONLY) => {
  const files = [input, output].map((bytes) => new File(Buffer.from(bytes as string)));
  const table = new FdTable().set(0, new Description(files[0]!)).set(1, new Description(files[1]!, how));
  return {table, output: files[1]!, offsets: () => [table.get(0)!.offset, table.get(1)!.offset]};
};
const run = ({elf}: Program, table: FdTable) => runProgram(() => startUserspace(translate(elf), {argv: ['/tool']}), table);

/** The same program on Linux, its standard input and output the same files. */
function native({file}: Program, input: string | Uint8Array, initial: string | Uint8Array, how = 'r+') {
  const from = join(work, 'input'), to = join(work, 'output');
  writeFileSync(from, input);
  writeFileSync(to, initial);
  const stdin = openSync(from, 'r'), stdout = openSync(to, how);
  const child = spawnSync(file, [], {stdio: [stdin, stdout, 'pipe'], timeout: 3000});
  closeSync(stdin);
  closeSync(stdout);
  assert.ifError(child.error);
  assert.equal(child.signal, null);
  return {status: child.status, bytes: readFileSync(to)};
}

const halt = 'mov $60,%eax; syscall';
/** Ends 37 where each call returned what it should, 91 where one did not. */
const ending = `mov $37,%edi; jmp quit; bad: mov $91,%edi; quit: ${halt}`;
const copy = assemble(`
  lea transfer(%rip),%r10; call *%r10; mov %eax,%edi; ${halt}; ud2
  transfer: sub $16,%rsp
  next: mov %rsp,%rsi; mov $5,%edx; xor %edi,%edi; xor %eax,%eax; syscall
  test %rax,%rax; js error; je finish; mov %eax,%edx; mov $1,%edi; mov $1,%eax; syscall
  cmp %edx,%eax; jne error; jmp next
  finish: mov $3,%eax; xor %edi,%edi; syscall; test %rax,%rax; jne error
  mov $37,%eax; jmp back; error: mov $91,%eax; back: add $16,%rsp; ret`);

/** The program does on lent files what it does on Linux. */
async function same(program: Program, input: string | Uint8Array, initial: string | Uint8Array, how = O.WRONLY as number) {
  const expected = native(program, input, initial, how & O.APPEND ? 'a+' : 'r+'), files = lent(input, initial, how);
  assert.equal(expected.status, 37);
  assert.equal(await run(program, files.table), expected.status);
  assert.deepEqual(Buffer.from(files.output.bytes()), expected.bytes);
  return files;
}

test('a file is copied a piece at a time, and closing a descriptor closes the program\'s own', async () => {
  const input = Buffer.from('comes through the file\n\x00\xff', 'latin1');
  const {table, offsets} = await same(copy, input, '');
  assert.deepEqual(offsets(), [input.length, input.length]);
  assert.ok(table.get(0));
});

test('positioned calls move no offset, a call of nothing looks at no address, and a bad address is EFAULT', async () => {
  const {offsets} = await same(assemble(`
    mov $17,%eax; xor %edi,%edi; lea storage(%rip),%rsi; mov $3,%edx; mov $2,%r10d; syscall
    cmp $3,%eax; jne bad; mov $18,%eax; mov $1,%edi; mov $1,%r10d; syscall
    cmp $3,%eax; jne bad
    xor %eax,%eax; xor %edi,%edi; lea storage+2(%rip),%rsi; mov $1,%edx; syscall
    cmp $1,%eax; jne bad
    mov $1,%eax; mov $1,%edi; lea -1(%rip),%rsi; xor %edx,%edx; syscall; test %rax,%rax; jne bad
    xor %eax,%eax; xor %edi,%edi; lea _start(%rip),%rsi; mov $1,%edx; syscall; cmp $-${E.FAULT},%rax; jne bad
    ${ending}`, '.data\nstorage: .space 3'), 'ABCDE', '.....');
  assert.deepEqual(offsets(), [1, 0]);
});

test('memory that ends inside a read\'s range takes what fits', async () => {
  const {table} = lent('ABCDE', '');
  assert.equal(await run(assemble(`xor %eax,%eax; xor %edi,%edi; lea storage+2(%rip),%rsi; mov $3,%edx; syscall
    cmp $1,%eax; jne bad; ${ending}`, '.data\nstorage: .space 3'), table), 37);
  assert.equal(table.get(0)!.offset, 1);
});

test('what appends is written at the end, wherever it is asked to be, and moves no offset', async () => {
  const {offsets} = await same(assemble(`
    mov $18,%eax; mov $1,%edi; lea value(%rip),%rsi; mov $1,%edx; xor %r10d,%r10d; syscall
    cmp $1,%eax; jne bad; ${ending}`, '.data\nvalue: .byte 90'), '', 'ABC', O.WRONLY | O.APPEND);
  assert.deepEqual(offsets(), [0, 0]);
});

test('sendfile moves the offset it is given, or the file\'s', async () => {
  const {offsets} = await same(assemble(`
    mov $40,%eax; mov $1,%edi; xor %esi,%esi; lea from(%rip),%rdx; mov $3,%r10d; syscall
    cmp $3,%eax; jne bad; cmpq $4,from(%rip); jne bad
    mov $40,%eax; mov $1,%edi; xor %esi,%esi; xor %edx,%edx; mov $100,%r10d; syscall
    cmp $6,%eax; jne bad
    mov $40,%eax; mov $1,%edi; xor %esi,%esi; xor %edx,%edx; mov $100,%r10d; syscall
    test %eax,%eax; jne bad; ${ending}`, '.data\nfrom: .quad 1'), 'abcdef', '');
  assert.deepEqual(offsets(), [6, 9]);
});

test('descriptors: closed, unopened, opened the other way, made twice', async () => {
  await same(assemble(`
    mov $1,%eax; mov $8,%edi; syscall; cmp $-${E.BADF},%rax; jne bad
    mov $1,%eax; xor %edi,%edi; mov $1,%edx; syscall; cmp $-${E.BADF},%rax; jne bad
    mov $33,%eax; mov $1,%edi; mov $5,%esi; syscall; cmp $5,%eax; jne bad
    mov $33,%eax; mov $5,%edi; mov $5,%esi; syscall; cmp $5,%eax; jne bad
    mov $33,%eax; mov $9,%edi; mov $5,%esi; syscall; cmp $-${E.BADF},%rax; jne bad
    mov $3,%eax; mov $1,%edi; syscall; test %eax,%eax; jne bad
    mov $3,%eax; mov $1,%edi; syscall; cmp $-${E.BADF},%rax; jne bad
    mov $1,%eax; mov $5,%edi; lea value(%rip),%rsi; mov $1,%edx; syscall; cmp $1,%eax; jne bad
    ${ending}`, '.data\nvalue: .byte 90'), 'input', '');
});

test('a descriptor closed on exec is not the program\'s, and stays its lender\'s', async () => {
  const {table} = lent('input', '');
  table.set(0, table.get(0)!, {cloexec: true});
  assert.equal(await run(assemble(`xor %eax,%eax; xor %edi,%edi; mov $-1,%rsi; mov $1,%edx; syscall
    cmp $-${E.BADF},%rax; jne bad; ${ending}`), table), 37);
  assert.ok(table.get(0));
});

test('a call it may not make ends the run, and says which', async () => {
  const {table} = lent('', '');
  await assert.rejects(run(assemble(`mov $16,%eax; syscall; mov $99,%edi; ${halt}`), table), /system call 16/);
});
