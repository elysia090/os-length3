import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {openUserspace, startUserspace} from '../../sods/src/sdk/userspace.ts';
import {assemble, guest} from '../../sods/test/elf-fixture.mjs';
import {compilerBytes} from './package-compiler.mjs';
import {runFileProcess} from '../file-process.ts';
import {Description, FdTable} from '../kernel/fd.ts';
import {E, File, mountTarget, Vfs} from '../kernel/fs.ts';
import {ReadLifetimeError} from '../kernel/read-lifetime.ts';

const translate = await openUserspace(compilerBytes(process.env.SODS_WASM));
const run = (image, table, options) => runFileProcess(() => startUserspace(image, options), table);
const halt = 'mov $60,%eax; syscall';
const copy = assemble(guest(`
  lea transfer(%rip),%r10; call *%r10; mov %eax,%edi; ${halt}; ud2
  transfer: sub $16,%rsp
  next: mov %rsp,%rsi; mov $5,%edx; xor %edi,%edi; xor %eax,%eax; syscall
  test %rax,%rax; js error; je finish; mov %eax,%edx; mov $1,%edi; mov $1,%eax; syscall
  cmp %edx,%eax; jne error; jmp next
  finish: mov $3,%eax; xor %edi,%edi; syscall; test %rax,%rax; jne error
  mov $37,%eax; jmp back; error: mov $91,%eax; back: add $16,%rsp; ret`));
function files(vfs, input, output, flags=1) {
  const table = new FdTable();
  table.install(new Description('file', {node:vfs.writeFile('/input',input)}), {fd:0});
  table.install(new Description('file', {node:vfs.writeFile('/output',output),flags}), {fd:1});
  return table;
}
function native(fixture, input, initial, outputFlags='r+') {
  const dir = mkdtempSync(join(tmpdir(),'tslinux-fds-'));
  try {
    const from=join(dir,'input'), to=join(dir,'output');
    writeFileSync(from,input); writeFileSync(to,initial);
    const stdin=openSync(from,'r'), stdout=openSync(to,outputFlags);
    let child;
    try { child=spawnSync(fixture.file,[],{stdio:[stdin,stdout,'pipe'],timeout:3000}); }
    finally { closeSync(stdin);closeSync(stdout); }
    assert.ifError(child.error); assert.equal(child.signal,null);
    return {status:child.status, bytes:readFileSync(to)};
  } finally { rmSync(dir,{recursive:true,force:true}); }
}

test('the same cold x86 ELF copies regular files on Linux and through the actual TSLinux VFS and descriptor table',async()=>{
  const input=Buffer.from('tslinux comes through the file\n\x00\xff','latin1'), initial=Buffer.alloc(0);
  const result=native(copy,input,initial);
  assert.equal(result.status,37); assert.deepEqual(result.bytes,input);
  const vfs=new Vfs(),table=files(vfs,input,initial);
  const image=translate(vfs.writeFile('/tool',copy.elf,0o755).bytes());
  try {
    assert.equal(await run(image,table,{argv:['/tool']}),result.status);
    assert.deepEqual(Buffer.from(vfs.readFile('/output')),result.bytes);
    assert.equal(table.get(0).offset,input.length); assert.equal(table.get(1).offset,input.length);
    assert.equal(table.get(0).refs,1,'guest close only retires its own slot');
    assert.ok(image.work.units>0);
  } finally { table.letGo(); }
});

test('pread/pwrite do not move offsets; partial mapped ranges and errno retire exactly once',async()=>{
  const f=assemble(guest(`
    mov $17,%eax; xor %edi,%edi; lea storage(%rip),%rsi; mov $3,%edx; mov $2,%r10d; syscall;
    cmp $3,%eax; jne fail; mov $18,%eax; mov $1,%edi; mov $1,%r10d; syscall;
    cmp $3,%eax; jne fail
    xor %eax,%eax; xor %edi,%edi; lea storage+2(%rip),%rsi; mov $3,%edx; syscall
    cmp $1,%eax; jne fail
    mov $1,%eax; mov $1,%edi; lea -1(%rip),%rsi; xor %edx,%edx; syscall; test %rax,%rax; jne fail
    xor %eax,%eax; xor %edi,%edi; lea _start(%rip),%rsi; mov $1,%edx; syscall; cmp $-14,%rax; jne fail
    mov $37,%edi; jmp quit; fail: mov $91,%edi; quit: ${halt}`,'.data\nstorage: .space 3'));
  const vfs=new Vfs(), table=files(vfs,'ABCDE','.....');
  try {
    assert.equal(await run(translate(f.elf),table),37);
    assert.equal(new TextDecoder().decode(vfs.readFile('/output')),'.CDE.');
    assert.equal(table.get(0).offset,1); assert.equal(table.get(1).offset,0);
  } finally { table.letGo(); }
});

test('closed-on-exec, bad access, unsupported syscalls, and lazy-read lifetime failure preserve other owners',async()=>{
  const vfs=new Vfs(),table=files(vfs,'input','');
  try {
    table.setCloexec(0,true);
    const bad=assemble(guest(`xor %eax,%eax; xor %edi,%edi; mov $-1,%rsi; mov $1,%edx; syscall
      cmp $-${E.BADF},%rax; jne bad; mov $1,%eax; mov $8,%edi; syscall; cmp $-${E.BADF},%rax; jne bad
      mov $37,%edi; jmp quit; bad: mov $91,%edi; quit: ${halt}`));
    assert.equal(await run(translate(bad.elf),table),37);
    assert.equal(table.get(0).closed,false);
    // ioctl on a regular descriptor is not implemented by the standalone pipe/tty service.
    const unknown=assemble(guest(`mov $16,%eax; syscall; mov $99,%edi; ${halt}`));
    await assert.rejects(run(translate(unknown.elf),table),/unsupported regular-file process syscall: 16/);
    const d=new Description('file');
    d.node=mountTarget(vfs).file('/lazy',0o444,4,()=>{ d.offset=2; d.offset=0; return Uint8Array.of(1,2,3,4); },'pinned');
    assert.ok(d.node instanceof File);
    table.install(d,{fd:0});
    await assert.rejects(run(translate(copy.elf),table),ReadLifetimeError);
    assert.equal(d.offset,0); assert.equal(d.refs,1); assert.equal(vfs.readFile('/output').length,0);
  } finally { table.letGo(); }
});

test('Linux append pwrite uses EOF without changing the file offset', async()=>{
  const f=assemble(guest(`mov $18,%eax; mov $1,%edi; lea value(%rip),%rsi; mov $1,%edx; xor %r10d,%r10d; syscall
    cmp $1,%eax; jne bad; mov $37,%edi; jmp quit; bad: mov $91,%edi; quit: ${halt}`,'.data\nvalue: .byte 90'));
  const oracle=native(f,new Uint8Array(0),Buffer.from('ABC'),'a+');
  const vfs=new Vfs(),table=files(vfs,'','ABC',0x401);
  try {
    assert.equal(oracle.status,37); assert.equal(oracle.bytes.toString(),'ABCZ');
    assert.equal(await run(translate(f.elf),table),oracle.status);
    assert.deepEqual(Buffer.from(vfs.readFile('/output')),oracle.bytes);
    assert.equal(table.get(1).offset,0);
  } finally { table.letGo(); }
});

test('sendfile observes a live source through a lazy destination, without publishing bytes from a stale offset',async()=>{
  const f=assemble(guest(`mov $40,%eax; mov $1,%edi; xor %esi,%esi; xor %edx,%edx; mov $4,%r10d; syscall
    mov $37,%edi; ${halt}`));
  const vfs=new Vfs(), table=files(vfs,'abcd',''), source=table.get(0);
  const sink=mountTarget(vfs).file('/deferred',0o666,2,()=>{
    source.offset=1; source.offset=0; return Uint8Array.of(0x77,0x77);
  },'deferred-original');
  table.install(new Description('file',{node:sink,flags:1}),{fd:1});
  try {
    await assert.rejects(run(translate(f.elf),table),ReadLifetimeError);
    assert.deepEqual([...vfs.readFile('/deferred')],[0x77,0x77]);
    assert.equal(source.offset,0); assert.equal(table.get(1).offset,0);
  } finally { table.letGo(); }
});

// The kernel duplicate operation retains and publishes the new owner before
// the displaced regular description's real last-release callback. A reentrant
// close belongs to the replacement; the outer call must not reinstall it.
test('dup2 transfers a slot before the displaced description retires',()=>{
  const table=new FdTable(), incoming=new Description('file'),old=new Description('file');
  try {
    table.install(incoming,{fd:3,cloexec:true});table.install(old,{fd:4,cloexec:true});
    let releases=0;
    old.gone=()=>{
      releases++;
      assert.equal(table.get(4),incoming);assert.equal(table.cloexec(4),false);assert.equal(incoming.refs,2);
      assert.equal(table.close(4),true); // The regular source remains owned by descriptor 3.
    };
    assert.equal(table.duplicateTo(-1,4),-1);assert.equal(table.get(4),old);
    assert.equal(table.duplicateTo(3,3),3);assert.equal(table.cloexec(3),true);
    assert.equal(table.duplicateTo(3,4),4);assert.equal(releases,1);assert.equal(old.closed,true);
    assert.equal(table.get(4),null);assert.equal(table.get(3),incoming);assert.equal(incoming.refs,1);
  } finally {table.letGo();}
  assert.equal(incoming.closed,true);
});
