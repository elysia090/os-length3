import test from 'node:test';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {assemble,guest,halt,translate} from './native-oracle.mjs';
import {run} from '../src/index.mjs';

test('getpgrp, getsid and getpgid name the actual private leader, not any host group or PID', async()=>{
  const rows=['mov $39,%eax;syscall;mov %rax,%r12;mov $111,%eax;syscall;cmp %r12,%rax;jne fail'];
  for(const nr of [121,124]){
    for(const pid of ['xor %edi,%edi','mov %r12,%rdi','movabs $0x100000000,%rdi;or %r12,%rdi']){
      rows.push(`${pid};mov $${nr},%eax;syscall;cmp %r12,%rax;jne fail`);
    }
    rows.push(`mov $-1,%rdi;mov $${nr},%eax;syscall;cmp $-3,%rax;jne fail`);
  }
  const f=assemble(guest(rows.join('\n')+'\nmov $37,%edi;'+halt+';fail:mov $91,%edi;'+halt));
  const n=spawnSync('python3',['-c','import subprocess,sys;sys.exit(subprocess.run([sys.argv[1]],start_new_session=True).returncode)',f.file],{timeout:1500});
  assert.ifError(n.error);assert.equal(n.status,37);assert.equal(await run(translate(f.elf),()=>assert.fail('no transport')),37);
});

test('query the 64-process and 64-slot limits, including self, bad PID, bad resource and a bad old-limit pointer',async()=>{
  const rows=['mov $39,%eax;syscall;mov %rax,%r12'];
  const check=(who,resource,out,n)=>`${who};movabs $${resource},%rsi;xor %edx,%edx;${out};mov $302,%eax;syscall;cmp $${n},%rax;jne fail`;
  for(const [resource,val] of [[6,64],[7,64]]){
    rows.push(check('mov %r12,%rdi',resource,'lea slot(%rip),%r10',0),
      `cmpq $${val},slot(%rip);jne fail;cmpq $${val},slot+8(%rip);jne fail`,
      check('xor %edi,%edi',resource,'xor %r10d,%r10d',0),check('xor %edi,%edi',resource,'mov $1,%r10d',-14));
  }
  rows.push(check('mov $-1,%rdi',97,'mov $1,%r10d',-3),check('xor %edi,%edi',97,'mov $1,%r10d',-22));
  const f=assemble(guest(rows.join('\n')+'\nmov $37,%edi;'+halt+';fail:mov $91,%edi;'+halt,'.data\nslot:.fill 16,1,0xab'));
  const native=spawnSync('python3',['-c','import os,sys,resource as r; r.setrlimit(r.RLIMIT_NOFILE,(64,64)); r.setrlimit(r.RLIMIT_NPROC,(64,64)); os.execv(sys.argv[1],[sys.argv[1]])',f.file],{timeout:1500});
  assert.ifError(native.error);assert.equal(native.status,37);assert.equal(await run(translate(f.elf),()=>assert.fail()),37);
});

test('limit queries use the Linux integer argument widths and return two full-width fields', async () => {
  // The child owns these limits. No host PID or inherited session is assumed.
  const input = assemble(guest(`
    mov $39,%eax; syscall; mov %rax,%r12
    movabs $0x100000000,%rdi; or %r12,%rdi
    movabs $0x100000006,%rsi; xor %edx,%edx; lea slots(%rip),%r10
    mov $302,%eax; syscall; mov %rax,returns(%rip)
    movabs $0x100000007,%rdi; lea slots+16(%rip),%rsi
    mov $97,%eax; syscall; mov %rax,returns+8(%rip)
    movabs $0x1ffffffff,%rdi; mov $99,%esi; xor %edx,%edx; lea slots+32(%rip),%r10
    mov $302,%eax; syscall; mov %rax,returns+16(%rip)
    xor %edi,%edi; mov $99,%esi; mov $302,%eax; syscall; mov %rax,returns+24(%rip)
    mov $6,%edi; xor %esi,%esi; mov $97,%eax; syscall; mov %rax,returns+32(%rip)
    mov $99,%edi; mov $97,%eax; syscall; mov %rax,returns+40(%rip)
    xor %edi,%edi; mov $6,%esi; xor %edx,%edx; xor %r10d,%r10d
    mov $302,%eax; syscall; mov %rax,returns+48(%rip)
    mov $1,%edi; lea returns(%rip),%rsi; mov $104,%edx; mov $1,%eax; syscall
    mov $37,%edi; ${halt}`,
    '.data\nreturns:.zero 56\nslots:.fill 48,1,0xa5'));
  const native = spawnSync('python3', ['-c',
    'import os,resource as r,sys; r.setrlimit(r.RLIMIT_NOFILE,(64,64)); r.setrlimit(r.RLIMIT_NPROC,(64,64)); os.execv(sys.argv[1],[sys.argv[1]])',
    input.file], {timeout: 1500});
  assert.ifError(native.error);
  assert.equal(native.status, 37);
  const words = Array.from({length: 11}, (_, i) => native.stdout.readBigInt64LE(i * 8));
  assert.deepEqual(words, [0n, 0n, -3n, -22n, -14n, -22n, 0n, 64n, 64n, 64n, 64n]);
  assert.equal(native.stdout.length, 104);
  assert.deepEqual(native.stdout.subarray(88), Buffer.alloc(16, 0xa5));
  const written = [];
  assert.equal(await run(translate(input.elf), (fd, bytes) => {
    assert.equal(fd, 1);
    written.push(Buffer.from(bytes));
    return bytes.length;
  }), 37);
  assert.deepEqual(Buffer.concat(written), native.stdout);
});
