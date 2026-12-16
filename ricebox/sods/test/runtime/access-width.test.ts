import {globalWord} from './loader-meter.ts';
import assert from 'node:assert/strict';
import test from 'node:test';
import {assemble,guest,halt,translate,startWitness} from './native-oracle.ts';
import {meterFunction} from './access-meter.ts';

test('private measurement observes actual nine-byte reads and three four-byte writes, not an architectural scratch register',async()=>{
  const cases=[
    {body:'lea name(%rip),%rdi; xor %esi,%esi; mov $2,%eax; syscall',
     data:'name:.asciz "/dev/tty"',count:1n,read:9n,write:0n},
    {body:'mov $102,%eax; syscall; lea ids(%rip),%rdi; lea ids+4(%rip),%rsi; lea ids+8(%rip),%rdx; mov $118,%eax; syscall',
     data:'ids:.zero 12',count:3n,read:0n,write:12n},
  ];
  for(const c of cases){
    const f=assemble(guest('movabs $0x123456789abcdef,%r13; '+c.body+'; mov $37,%edi; '+halt,'.data\n'+c.data));
    const measured=meterFunction(translate(f.elf).bytes,[0x7e,0x7e,0x7f],[0x7f]);
    const e: WebAssembly.Exports=(await WebAssembly.instantiate(measured,{io:{write:()=>assert.fail()}})).instance.exports;
    assert.equal(startWitness(e,1,0,1),37);
    assert.equal(globalWord(e,'__test_syscall_count'),c.count);
    assert.equal(globalWord(e,'__test_read_width'),c.read);assert.equal(globalWord(e,'__test_write_width'),c.write);
    assert.equal(globalWord(e,'g13'),0x123456789abcdefn);
  }
});
