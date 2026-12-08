import assert from "node:assert/strict";
import test from "node:test";
import {spawnSync} from "node:child_process";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";

const end="mov $37,%edi; "+halt, suffix=["b","w","l","q"];
const put=(label,n)=>`mov $1,%edi; mov $1,%eax; lea ${label}(%rip),%rsi; mov $${n},%edx; syscall`;
const bytes=Buffer.from(Array.from({length:256},(_,i)=>(i*61+19)&255));
const flagsMask=0xcd5n;

test("REP MOVS matches native and ordered whole-element snapshots for overlap in both directions",async()=>{
  const cases=[],code=[],init=[],row=288;
  for(let sh=0;sh<=3;sh++)for(const back of [false,true])for(const delta of [-72,-18,-9,-7,-3,-1,0,1,3,7,9,18,72]){
    const w=1<<sh,n=72/w,src=back?144:88,dst=src+delta,base="records+"+(row*cases.length);
    cases.push({w,n,src,dst,back});init.push(".byte "+Array.from(bytes).join(",")+"\n.zero 32");
    code.push(`lea ${base}+${src}(%rip),%rsi; lea ${base}+${dst}(%rip),%rdi; mov $${n},%ecx
      mov $0x7fffffff,%r8d; add $1,%r8d; ${back?"std":"cld"}; rep movs${suffix[sh]}
      mov %rsi,${base}+256(%rip); mov %rdi,${base}+264(%rip); mov %rcx,${base}+272(%rip)
      ${put("records",0)}; mov %r11,%r8; and $0xcd5,%r8d; mov %r8,${base}+280(%rip); cld
      lea ${base}(%rip),%r8; sub %r8,${base}+256(%rip); sub %r8,${base}+264(%rip)`);
  }
  const f=assemble(guest(code.join("\n")+"\n"+put("records",row*cases.length)+"; "+end,".data\nrecords:\n"+init.join("\n")));
  const result=await compare(f);assert.equal(result.status,37);const out=Buffer.concat(result.output[0]);assert.equal(out.length,row*cases.length);
  for(const [i,{w,n,src,dst,back}] of cases.entries()){
    const record=out.subarray(row*i,row*(i+1)),expect=Buffer.from(bytes),step=back?-w:w;
    for(let k=0;k<n;k++){const at=src+step*k;expect.set(Buffer.from(expect.subarray(at,at+w)),dst+step*k);}
    assert.deepEqual(record.subarray(0,256),expect);
    assert.deepEqual([256,264,272,280].map(j=>record.readBigUInt64LE(j)),[BigInt(src+n*step),BigInt(dst+n*step),0n,BigInt(back?0xc94:0x894)]);
  }
});

const S=0x406000,D=0x408000, layout=(s,d)=>`ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); s PT_LOAD FLAGS(${s}); d PT_LOAD FLAGS(${d}); }
  SECTIONS { . = 0x401000; .text : { *(.text) } :x . = 0x406000; .s : { *(.s) } :s . = 0x408000; .d : { *(.d) } :d }`;
const witnessNames=[["si",6],["di",7],["rcx",1],["flags",16],["after",15]];
const mask64=x=>BigInt.asUintN(64,x);

test("REP faults at the first incomplete element, preserving both indices and the full remaining count",async()=>{
  for(const [back,so,dof,sflags,dflags,count,done,linux] of [
    [0,64,4077,4,6,0x100000000n,2,true],[0,4073,64,4,6,0x100000001n,2,true],
    [1,9,64,4,6,0xffffffffffffffffn,2,true],[1,72,13,4,6,9n,2,true],
    [0,25,41,0,6,3n,0,true],[1,45,34,4,4,4n,0,true],[0,25,41,2,6,1n,0,false],
    [0,25,41,0,4,0x100000001n,0,true]
  ]){
    const f=assemble(guest(`mov $${S+so},%esi; mov $${D+dof},%edi; movabs $0x${count.toString(16)},%rcx
      mov $0x7fffffff,%r8d; add $1,%r8d; ${back?"std":"cld"}; rep movsq; mov $1,%r15d; cld; ${end}`,
      '.section .s,"aw"\n.fill 4096,1,0x6c\n.section .d,"aw"\n.fill 4096,1,0xa5'),layout(sflags,dflags));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);if(linux)assert.equal(n.signal,"SIGSEGV");else assert.equal(n.status,37);
    const {instance:{exports:e}}=await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,witnessNames),{io:{write(){assert.fail();}}});
    const data=new Uint8Array(e.memory.buffer,D-0x401000,4096);const expect=Buffer.alloc(4096,0xa5);
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    for(let k=0;k<done;k++){const d=dof+(back?-8:8)*k;expect.fill(0x6c,d,d+8);}
    assert.deepEqual(Buffer.from(data),expect);const inc=BigInt((back?-8:8)*done);
    assert.deepEqual([e.si.value,e.di.value,mask64(e.rcx.value),e.flags.value&flagsMask,e.after.value],
      [BigInt(S+so)+inc,BigInt(D+dof)+inc,count-BigInt(done),BigInt(back?0xc94:0x894),0n]);
  }
});

test("zero count does not touch either invalid pointer; FS applies only to the source across wrapped raw offsets",async()=>{
  const f=assemble(guest(`lea src+16(%rip),%rsi; mov $0x1002,%edi; mov $158,%eax; syscall
    movabs $0x1000000000000000,%rsi; movabs $0x2000000000000000,%rdi; xor %ecx,%ecx; std; .byte 0xf3,0x64,0x48,0xa5
    mov %rsi,records(%rip); mov %rdi,records+8(%rip)
    mov $-4,%rsi; lea out(%rip),%rdi; mov $3,%ecx; cld; .byte 0x64,0xf3,0x66,0xa5
    mov %rsi,records+16(%rip); lea out(%rip),%rdx; sub %rdx,%rdi; mov %rdi,records+24(%rip)
    ${put("records",32)}; ${put("out",8)}; ${end}`,
    '.data\nsrc: .byte '+Array.from(bytes.subarray(0,32)).join(",")+'\nout:.fill 8,1,0xee\nrecords:.zero 32'));
  const a=await compare(f);const out=Buffer.concat(a.output[0]);assert.equal(a.status,37);
  assert.deepEqual([0,8,16,24].map(i=>out.readBigUInt64LE(i)),[0x1000000000000000n,0x2000000000000000n,2n,6n]);
  assert.deepEqual(out.subarray(32),Buffer.from([...bytes.subarray(12,18),0xee,0xee]));
});

// Test-only meter for a guest fixture that reserves R13. Instrument the
// *existing* private Wasm span function (identified by its signature), not
// the guest's REP entry. No new production counter, import, or host fast path.
function meterSpans(bin) {
  const b=Buffer.from(bin), leb=n=>{const a=[];do{const k=n&127;n>>>=7;a.push(k|(n?128:0));}while(n);return a;};
  let p=8,t=-1,fn=-1;
  const u=()=>{let n=0,s=0,x;do{x=b[p++];n+=(x&127)*2**s;s+=7;}while(x&128);return n;};
  while(p<b.length){
    const at=p,kind=b[p++],len=u(),next=p+len;
    if(kind===1){const n=u();for(let i=0;i<n;i++){
      assert.equal(b[p++],0x60);const k=u(),args=b.subarray(p,p+k);p+=k;const m=u(),out=b.subarray(p,p+m);p+=m;
      if(args.equals(Buffer.from([0x7e,0x7e,0x7f,0x7f]))&&out.equals(Buffer.from([0x7e]))){assert.equal(t,-1);t=i;}
    }}else if(kind===3){const n=u();for(let i=0;i<n;i++)if(u()===t){assert.equal(fn,-1);fn=i;}}
    else if(kind===10){
      assert.ok(fn>=0);const n=u(),bodies=[Buffer.from(leb(n))];
      for(let i=0;i<n;i++){
        const k=u(),code=b.subarray(p,p+k);p+=k;
        if(i!==fn){bodies.push(Buffer.from(leb(k)),code);continue;}
        assert.equal(code[0],0); // zero local declaration groups
        const inc=Buffer.from([0x23,13,0x42,1,0x7c,0x24,13]); // R13 += 1, before any permission decision
        bodies.push(Buffer.from(leb(k+inc.length)),code.subarray(0,1),inc,code.subarray(1));
      }
      const payload=Buffer.concat(bodies);return Buffer.concat([b.subarray(0,at),Buffer.from([10,...leb(payload.length)]),payload,b.subarray(next)]);
    }
    p=next;
  }
  assert.fail("no span body to meter");
}

test("a warm cold-fragment REP probes each permission span once, independent of count or destructive overlap",async()=>{
  const call=(src,dst,count)=>`lea ${src}(%rip),%rsi; lea ${dst}(%rip),%rdi; mov $${count},%ecx; call *entry(%rip); ${put("mark",1)}`;
  const f=assemble(guest([call("buf","buf+1",0),call("buf","buf+1",1),call("buf","buf+1",1024),
    call("buf","buf+1400",1024),end,"cold: rep movsb; ret"].join("\n"),
    ".data\nentry:.quad cold\nmark:.byte 7\nbuf:.fill 2450,1,0x31"));
  const native=spawnSync(f.file,[],{timeout:1000});assert.ifError(native.error);assert.equal(native.status,37);
  assert.deepEqual(native.stdout,Buffer.alloc(4,7));
  const image=translate(f.elf),counts=[],work=[];let e;
  ({instance:{exports:e}}=await WebAssembly.instantiate(meterSpans(image.bytes),{io:{write(fd,off,n){
    assert.equal(fd,1);assert.deepEqual(new Uint8Array(e.memory.buffer,off,n),Uint8Array.of(7));
    counts.push(e.g13.value);work.push([image.work.decoded,image.work.emitted,image.work.compiled,image.work.links]);return n;
  }}}));
  const resume=image.connect(e);assert.equal(startWitness(e,1,0,1),-2);assert.equal(await resume(),37);
  assert.deepEqual(counts,[0n,2n,4n,6n]);assert.deepEqual(work.slice(1),[work[0],work[0],work[0]]);
  assert.ok(Number.isInteger(work[0][0]) && work[0][0]>=0);assert.ok(work[0][1]>0);assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
});

test("both permissions are rechecked at either mapping boundary, not once for the whole range",async()=>{
  const script=`ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); a PT_LOAD FLAGS(4); b PT_LOAD FLAGS(6); c PT_LOAD FLAGS(6); d PT_LOAD FLAGS(2); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :x . = 0x406000;
    .a : { *(.a) } :a .b : { *(.b) } :b . = 0x409000; .c : { *(.c) } :c .d : { *(.d) } :d }`;
  const data='.section .a,"a"\na:.fill 4096,1,0x31\n.section .b,"aw"\nb:.fill 4096,1,0x79\n.section .c,"aw"\nc:.fill 4096,1,0xee\n.section .d,"aw"\nd:.fill 4096,1,0xee';
  for(const back of [false,true]){
    const k=back?28:0;
    const f=assemble(guest(`lea a+${4080+k}(%rip),%rsi; lea c+${4088+k}(%rip),%rdi
      mov $8,%ecx; ${back?"std":"cld"}; rep movsl; cld; ${end}`,data),script);
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
    const e=(await WebAssembly.instantiate(observeGlobals(meterSpans(translate(f.elf).bytes),[["meter",13]]),{io:{write(){assert.fail();}}})).instance.exports;
    assert.equal(startWitness(e,1,0,1),37);assert.equal(e.meter.value,6n);
    const buf=Buffer.from(e.memory.buffer,0x409000-0x401000+4080,48);
    assert.deepEqual(buf,Buffer.concat([Buffer.alloc(8,0xee),Buffer.alloc(16,0x31),Buffer.alloc(16,0x79),Buffer.alloc(8,0xee)]));
  }
});

test("a nonuniform 317-byte destructive REP copies the evolving eleven-byte period, not the original source",async()=>{
  const seed=Buffer.from(Array.from({length:337},(_,i)=>(37*i+19)&255));
  const f=assemble(guest(`lea payload(%rip),%rsi; lea payload+11(%rip),%rdi; mov $317,%ecx; cld; rep movsb
    ${put("payload",seed.length)}; ${end}`,".data\npayload: .byte "+Array.from(seed).join(",")));
  const a=await compare(f),expected=Buffer.from(seed);assert.equal(a.status,37);
  for(let i=0;i<317;i++)expected[i+11]=seed[i%11];
  assert.notEqual(expected[22],seed[11]); // a memmove snapshot has seed[11] here
  assert.deepEqual(Buffer.concat(a.output[0]),expected);
});
