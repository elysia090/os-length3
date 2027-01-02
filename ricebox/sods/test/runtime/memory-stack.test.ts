import {globalWord} from './loader-meter.ts';
import {wasmMemory,wasmNumber} from './startup-observation.ts';
import assert from "node:assert/strict";
import test from "node:test";
import {spawnSync} from "node:child_process";
import {assemble,compare,finish,guest,halt,leave,startWitness,translate,translated,translator,warm,type Fixture} from "./native-oracle.ts";
import {observeGlobals} from "./observe-globals.ts";
import {openDirect,run} from "../../src/sdk/index.ts";

const exit="mov $37,%edi; "+halt;
const native=(f: Fixture)=>{const n=spawnSync(f.file,[],{timeout:1500});assert.ifError(n.error);return n;};
const layout='ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :c . = 0x100410000; .data : { *(.data) } :d }';
const region=0x100410000n, input=Buffer.from(Array.from({length:128},(_,i)=>(i*79+3)&255));

test("PUSH reads the old address; POP uses the advanced RSP, and overlapping words are snapshots",async()=>{
  for(const [initial,op,src,dst,sp] of [
    ["","pushq -11(%rsp)",37,40,40],["","popq -5(%rsp)",48,51,56],["","popq (%rsp)",48,56,56],
    ["lea buf+4(%rip),%r12; mov $9,%r13d","pushq -3(%r12,%r13,2)",19,40,40],
    ["lea buf+8(%rip),%r13; mov $15,%r12d","popq -6(%r13,%r12,4)",48,62,56],
    ["","pushq buf+85(%rip)",85,40,40],["","popq buf+26(%rip)",48,26,56],
    ["","pushq %fs:-23(%rsp)",41,40,40],["","popq %fs:-6(%rsp)",48,66,56]
  ] as const){
    const f=assemble(guest(`mov $16,%esi; mov $0x1002,%edi; mov $158,%eax; syscall
      lea buf+48(%rip),%rsp; ${initial}; mov $0,%eax; cmp $1,%eax; std
      mov $39,%eax; syscall; mov %r11,before(%rip); ${op}
      mov $39,%eax; syscall; mov %r11,after(%rip); mov %rsp,saved(%rip); cld
      mov $1,%edi; lea buf(%rip),%rsi; mov $152,%edx; mov $1,%eax; syscall; ${exit}`,
      ".data\nbuf:.byte "+input.join(",")+"\nsaved:.quad 0\nbefore:.quad 0\nafter:.quad 0"),layout);
    const result=await compare(f);assert.equal(result.status,37,op);const raw=Buffer.concat(result.output[0]);
    const expected=Buffer.from(input);input.copy(expected,dst,src,src+8);assert.equal(raw.length,152,op);
    assert.deepEqual(raw.subarray(0,128),expected,op);assert.equal(raw.readBigUInt64LE(128),region+BigInt(sp),op);
    const flags=raw.readBigUInt64LE(136);assert.equal(flags&0x401n,0x401n);assert.equal(raw.readBigUInt64LE(144),flags,op);
  }
});

const segments='ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); s PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :c . = 0x100410000; .a : { *(.a) } :a . = 0x100420000; .s : { *(.s) } :s }';
test("source faults precede destination checks; a partial 8-byte operand never retires RSP or a partial store",async()=>{
  for(const pop of [false,true])for(const mask of [1,2,3]){
    const a=mask&1?4092:256, s=mask&2?(pop?4092:4100):512;
    const f=assemble(guest(`${warm('cold')}
      lea slot+${a}(%rip),%r12; lea st+${s}(%rip),%rsp
      mov $0,%eax; cmp $1,%eax; std; jmp *entry(%rip)
      cold: ${pop?"popq":"pushq"} (%r12); ${leave} mov $1,%r15d; cld; ${exit}`,
      '.section .a,"aw"\nslot:.fill 4096,1,0x59\n.section .s,"aw"\nst:.fill 4088,1,0xa3\nentry:.quad cold'),segments);
    const ref=native(f);assert.equal(ref.signal,"SIGSEGV");
    const image=translate(f.elf);
    const e: WebAssembly.Exports=(await WebAssembly.instantiate(observeGlobals(image.bytes,[["sp",4],["fl",16],["after",15],["operand",12]]),{io:{write(){assert.fail();}}})).instance.exports;
    const oldsp=0x100420000n+BigInt(s),address=region+BigInt(a),stack=pop?oldsp:oldsp-8n;
    const all=()=>[region,0x100420000n].map(base=>Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',base,4096n,4),4096)));
    const before=all(),lookups: [bigint,number][]=[];
    const resume=image.connect({...e,address(va: bigint,width: bigint,permission: number){if(va<region||va>=0x100430000n||va===0x100420ff8n)return wasmNumber(e,'address',va,width,permission);assert.equal(width,8n);lookups.push([va,permission]);return wasmNumber(e,'address',va,width,permission);}});
    await assert.rejects(finish(startWitness(e,1,0,1),resume),WebAssembly.RuntimeError);assert(translated(e,f,'cold'));
    const accesses=pop?[[stack,4],[address,2]]:[[address,4],[stack,2]];
    assert.deepEqual(lookups,mask&(pop?2:1)?accesses.slice(0,1):accesses);
    assert.equal(globalWord(e,'sp'),oldsp);assert.equal(globalWord(e,'operand'),address);assert.equal(globalWord(e,'after'),0n);
    assert.equal(globalWord(e,'fl')&0xcd5n,0x495n);assert.deepEqual(all(),before);
  }
});

test("a compiled pair uses exactly one whole-word lookup per operand and preserves an unrelated jump register",async()=>{
  // The first laps run on the process's own stack; the last on the data.
  const f=assemble(guest(`mov %rsp,%rbx; mov $5000,%ebp; lea warmed(%rip),%rax
    lea -64(%rbx),%rsp; lea -128(%rbx),%r13; jmp *pair(%rip)
    warmed: lea -64(%rbx),%rsp; lea -128(%rbx),%r13; dec %ebp; jnz pairbody
    lea target(%rip),%rax; lea data+48(%rip),%rsp; lea data+22(%rip),%r13; jmp *pair(%rip)
    pairbody: pushq (%r13); popq 27(%rsp); jmp *%rax
    target: ${exit}`,'.data\ndata:.byte '+input.join(",")+'\npair:.quad pairbody'),layout);
  assert.equal(native(f).status,37);const image=translate(f.elf);
  const e=(await WebAssembly.instantiate(image.bytes,{io:{write(){assert.fail();}}})).instance.exports;
  const checks: [bigint,bigint,number][]=[],resume=image.connect({...e,address(va: bigint,width: bigint,p: number){if(va>=region&&va<region+128n)checks.push([va,width,p]);return wasmNumber(e,'address',va,width,p);}});
  assert.equal(await finish(startWitness(e,1,0,1),resume),37);assert(translated(e,f,'pairbody'));
  assert.deepEqual(checks,[[region+22n,8n,4],[region+40n,8n,2],[region+40n,8n,4],[region+75n,8n,2]]);
  assert.deepEqual(Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',region+75n,8n,4),8)),input.subarray(22,30));
});

test("word-size memory stack operations agree with the CPU and LOCK is illegal on them",async()=>{
  for(const bytes of ["0x66,0xff,0x36","0x66,0x8f,0x06","0xf0,0xff,0x36","0xf0,0x8f,0x06"]){
    for(const skip of [false,true]){
      const f=assemble(guest(`lea dat(%rip),%rsi; ${skip?"jmp after;":""} .byte ${bytes}; after: ${exit}`,'.data\ndat:.quad 0'));
      const n=native(f),im=translate(f.elf);
      if(skip||!bytes.startsWith("0xf0")){assert.equal(n.status,37);assert.equal(await run(im,()=>assert.fail()),37);}
      else{assert.equal(n.signal,"SIGILL");await assert.rejects(run(im,()=>assert.fail()),WebAssembly.RuntimeError);}
    }
  }
});

test('ordinary Direct stack admits large arguments and their terminators across page boundaries', async () => {
  const first = 'A'.repeat(61477), second = 'B'.repeat(51767);
  const fixture = assemble(guest(`
    cmpq $4,(%rsp); jne fail
    mov 16(%rsp),%rsi; cmpb $65,(%rsi); jne fail
    cmpb $65,${first.length - 1}(%rsi); jne fail
    cmpb $0,${first.length}(%rsi); jne fail
    mov 24(%rsp),%r9; cmpb $66,${second.length - 1}(%r9); jne fail
    cmpb $0,${second.length}(%r9); jne fail
    mov 32(%rsp),%r9; cmpb $0,(%r9); jne fail
    cmpq $0,40(%rsp); jne fail
    mov 48(%rsp),%r9; cmpl $0x3d444e52,(%r9); jne fail
    mov $1,%edi; mov $24,%edx; mov $1,%eax; syscall; ${exit}
    fail: mov $71,%edi; ${halt}
  `));
  const argv = ['stack', first, second, ''], env = ['RND=checked'];
  const ref = spawnSync(fixture.file, argv.slice(1), {
    argv0: argv[0], env: { RND: 'checked' }, timeout: 7000,
  });
  assert.ifError(ref.error);
  assert.equal(ref.status, 37);
  const launch = await openDirect(new WebAssembly.Module(translator));
  for (let launchIndex = 0; launchIndex < 2; launchIndex++) {
    const output: Buffer[] = [];
    const status = await launch(fixture.elf, (fd, bytes) => {
      assert.equal(fd, 1);
      output.push(Buffer.from(bytes));
      return bytes.length;
    }, { argv, env, randomBytes: new Uint8Array(16) });
    assert.equal(status, ref.status);
    assert.deepEqual(Buffer.concat(output), ref.stdout);
  }
});
