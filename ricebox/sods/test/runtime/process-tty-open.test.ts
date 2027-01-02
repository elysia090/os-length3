import assert from 'node:assert/strict';
import {wasmNumber} from './startup-observation.ts';
import {native} from './native-pipes.ts';
import test from 'node:test';
import {assemble,guest,halt,translate} from './native-oracle.ts';
import {meterFunction,observeGlobals} from './observe-globals.ts';
import {run} from '../../src/sdk/index.ts';

const end='mov $37,%edi; '+halt, bad='bad: mov $99,%edi; '+halt;
const data='.data\n.byte 0xa5\npath:.asciz "/dev/tty"\nother:.asciz "/dev/ttyX"';
const call=(ptr='lea path(%rip),%rdi',flags='0x8802')=>
  ptr+'; movabs $'+flags+',%rsi; mov $-1,%rdx; movabs $0x100000002,%rax; syscall';
const want=(n: number)=>'cmp $'+n+',%rax; jne bad;';
function detached(f: ReturnType<typeof assemble>,n=1){
  return native(f,{argv:Array(n-1).fill('x'),newSession:true});
}
const noio=()=>assert.fail('unexpected guest I/O');
test('ordinary control-device opens in a detached Linux session return ENXIO without changing slots',async()=>{
  const calls=['0','1','2','0x8802','0x88901','0x100088902'].map(fl=>call(undefined,fl)+'; '+want(-6)).join('\n');
  const code='mov $1,%edi; mov $2,%esi; mov $1,%edx; mov $72,%eax; syscall; '+want(0)+
    calls+'mov $1,%edi; mov $1,%esi; mov $72,%eax; syscall; '+want(1)+
    'mov $1,%edi; xor %esi,%esi; xor %edx,%edx; mov $72,%eax; syscall; '+want(3)+end+'\n'+bad;
  const f=assemble(guest(code,data)),im=translate(f.elf);
  assert.equal(detached(f).status,37);for(let j=0;j<2;j++)assert.equal(await run(im,noio),37);
});
const layout=(perm: number)=>'ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); a PT_LOAD FLAGS(4); b PT_LOAD FLAGS('+perm+'); } SECTIONS { . = 0x402000; .text : { *(.text) } :x . = 0x407000; .a : { *(.a) } :a .b : { *(.b) } :b }';
const seam='.section .a,"a"\n.zero 4092\npath:.ascii "/dev"\n.section .b,"a"\n.ascii "/tty"\n.byte 0';
test('the guest path can span two readable mappings but not an unreadable suffix or an aliased 64-bit pointer',async()=>{
  for(const [perm,ptr,expected] of [[4,undefined,-6],[0,undefined,-14],[4,'movabs $0x100407ffc,%rdi',-14]] as const){
    const f=assemble(guest(call(ptr)+'; '+want(expected)+end+'\n'+bad,seam),layout(perm));
    assert.equal(detached(f).status,37);assert.equal(await run(translate(f.elf),noio),37);
  }
  const onlyName=assemble(guest(call()+'; '+want(-14)+end+'\n'+bad,
    '.section .a,"a"\n.zero 4088\npath:.ascii "/dev/tty"\n.section .b,"a"\n.byte 0'),layout(0));
  assert.equal(detached(onlyName).status,37);assert.equal(await run(translate(onlyName.elf),noio),37);
  const terminated=assemble(guest(call()+'; '+want(-6)+end+'\n'+bad,
    '.section .a,"a"\n.zero 4087\npath:.asciz "/dev/tty"\n.section .b,"a"\n.byte 0xaa'),layout(0));
  assert.equal(detached(terminated).status,37);assert.equal(await run(translate(terminated.elf),noio),37);
});
test('Sods checks the full fd table before the pathname; Linux comparison preserves slots under either error order',async t=>{
  const f=assemble(guest('mov $3,%r12d\nfill: mov $1,%edi; mov %r12d,%esi; mov $33,%eax; syscall; cmp %r12d,%eax; jne bad; inc %r12d; cmp $64,%r12d; jne fill\n'+
    'mov $63,%edi; mov $2,%esi; mov $1,%edx; mov $72,%eax; syscall; '+want(0)+
    call()+'; '+want(-24)+call('xor %edi,%edi')+
    '; mov $37,%r15d; cmp $-24,%rax; je slots_start; cmp $-14,%rax; jne bad; mov $38,%r15d\nslots_start: '+
    'xor %r12d,%r12d\nslots: mov %r12d,%edi; mov $1,%esi; mov $72,%eax; syscall; xor %ebx,%ebx; cmp $63,%r12d; jne checkflag; mov $1,%ebx\ncheckflag: cmp %ebx,%eax; jne bad; inc %r12d; cmp $64,%r12d; jne slots; '+
    'mov $26,%edi; mov $3,%eax; syscall; '+want(0)+call('xor %edi,%edi')+'; '+want(-14)+call()+'; '+want(-6)+
    'mov $1,%edi; xor %esi,%esi; xor %edx,%edx; mov $72,%eax; syscall; '+want(26)+'mov %r15d,%edi; '+halt+'\n'+bad,data));
  // Only the collision differs: Linux 6.8 Azure copies the path first (38);
  // Linux 7.2 checks the fd table first (37). Both check every subsequent slot.
  const n=detached(f);assert.ok(n.status===37||n.status===38,'native collision or fd state: '+n.status);
  assert.equal(n.stdout.length,0);assert.equal(n.stderr.length,0);
  t.diagnostic('native full table + null pathname: '+(n.status===37?'EMFILE':'EFAULT'));
  assert.equal(await run(translate(f.elf),noio),37); // Sods always promises EMFILE.
});
test('an unprovided name and O_PATH do not become a synthetic ENXIO or an ordinary descriptor',async()=>{
  for(const [ptr,flags,res] of [['lea other(%rip),%rdi','0',-2],[undefined,'0x200000',3]] as const){
    const f=assemble(guest('cmpq $1,(%rsp); je skip; '+call(ptr,flags)+'; '+want(res)+'\nskip: '+end+'\n'+bad,data));
    assert.equal(detached(f,2).status,37);const im=translate(f.elf);
    assert.equal(await run(im,noio,{argv:['guest']}),37);
    await assert.rejects(run(im,noio,{argv:['guest','take']}),WebAssembly.RuntimeError);
  }
});
test('an ordinary matching device name takes one nine-byte guest permission lookup',async()=>{
  const f=assemble(guest(call()+'; mov %rax,%r12; '+end,data)), im=translate(f.elf);
  const measured=meterFunction(im.bytes,[0x7e,0x7e,0x7f],[0x7f]);
  const e=(await WebAssembly.instantiate(observeGlobals(measured,[['count',13],['ret',12]]),{io:{write:noio}})).instance.exports;
  assert.equal(wasmNumber(e,'run',1,0,1,0n,0n),37);
  assert(e.ret instanceof WebAssembly.Global && e.count instanceof WebAssembly.Global);
  assert.equal(e.ret.value,-6n);assert.equal(e.count.value,1n);
});

test('no controlling terminal is independent of all three standard slots, and a failed open leaves fd 0 available',async()=>{
  const f=assemble(guest('mov $1,%edi; mov $56,%esi; mov $33,%eax; syscall; '+want(56)+
    [0,1,2].map(i=>'mov $'+i+',%edi; mov $3,%eax; syscall; '+want(0)).join(' ')+call()+'; '+want(-6)+
    'mov $56,%edi; xor %esi,%esi; xor %edx,%edx; mov $72,%eax; syscall; '+want(0)+
    'mov $56,%edi; lea tag(%rip),%rsi; mov $1,%edx; mov $1,%eax; syscall; '+want(1)+
    'xor %edi,%edi; lea tag+1(%rip),%rsi; mov $1,%edx; mov $1,%eax; syscall; '+want(1)+end+'\n'+bad,data+'\ntag:.ascii "AB"'));
  const n=detached(f);assert.equal(n.status,37);assert.deepEqual(n.stdout,Buffer.from('AB'));assert.equal(n.stderr.length,0);
  const out: Buffer[]=[];assert.equal(await run(translate(f.elf),(fd,x)=>{assert.equal(fd,1);out.push(Buffer.from(x));return x.length;}),37);
  assert.deepEqual(Buffer.concat(out),n.stdout);
});
