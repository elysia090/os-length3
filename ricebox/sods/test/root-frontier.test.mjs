import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {test} from 'node:test';
import {assemble,guest,halt,translate} from './native-oracle.mjs';
import {run} from '../src/index.mjs';
const B=4096;
const nope=()=>assert.fail('unexpected I/O'), args=n=>({argv:Array(n).fill('frontier'),env:[]});
function native(f,n=1){const r=spawnSync(f.file,args(n).argv.slice(1),{argv0:'frontier',env:{},timeout:2000,killSignal:'SIGKILL'});assert.ifError(r.error);assert.equal(r.signal,null);return r.status;}
const nops=n=>'.rept '+n+'\nnop\n.endr\n';
const stop=n=>'mov $'+n+',%edi; '+halt+'; ud2\n';
// Straight code, branches, calls and returns placed at the largest unit the
// compiler forms, so that each program continues in a second unit.
const programs={
  'an unchosen long arm':'mov (%rsp),%eax; cmp $1,%eax; jne never; '+stop(37)+'never:\n'+nops(40000)+stop(73),
  'a CALL whose return is in the next unit':'mov %rsp,%r12; xor %eax,%eax; jne target\n'+nops(B-6)+
    'call target\nresume: cmp %rsp,%r12; jne bad; cmp $1,%r8d; jne bad; '+stop(37)+'bad: '+stop(99)+'target: inc %r8d; ret',
  'a RET to an address the program pushed':'mov (%rsp),%eax; cmp $2,%eax; je real; lea after(%rip),%rax; push %rax; ret\nreal:\n'+
    nops(B+9)+'call callee\nafter: '+stop(37)+'callee: ret',
  'a loop through both units':'mov $4,%r13d; xor %r8d,%r8d; jmp main\nloop: inc %r8d; dec %r13d; jne main; mov %r8d,%edi; add $33,%edi; '+halt+
    '; ud2\nmain: test %r13d,%r13d; je loop\n'+nops(B+2)+'jmp loop',
  'a called line longer than one unit':'lea late(%rip),%rax; call *%rax; mov %r13d,%edi; '+halt+
    '; ud2\nlate: mov $35,%r13d\n'+nops(B-2)+'inc %r13d; inc %r13d; ret',
  'a branch at the last start':'mov (%rsp),%ecx; cmp $1,%ecx\n'+nops(B-3)+'jne other\n'+stop(37)+'other: '+stop(73),
  'a register JMP at the last start':'lea actual(%rip),%rax\n'+nops(B-2)+'jmp *%rax; ud2\nactual: '+stop(37),
  'exactly one full unit':nops(B-4)+stop(37),
};
for(const [name,body] of Object.entries(programs))test(name+' agrees with the CPU at every launch of one image',async()=>{
  const f=assemble(guest(body)),im=translate(f.elf);
  for(const n of [1,2,1])assert.equal(await run(im,nope,args(n)),native(f,n));
});
