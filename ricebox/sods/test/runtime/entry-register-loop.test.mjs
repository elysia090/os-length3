// Exercise every authorized entry of an actual fixed peer. The observation
// hook records the Wasm input; it never supplies a branch or changes a grant.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {open, openDirect, openFixed, run} from '../../src/index.mjs';
import {assemble, module} from './support.mjs';

const regs = {0:'rax', 1:'rcx', 2:'rdx', 3:'rbx', 8:'r8', 10:'r10', 15:'r15'};
const name = i => '%' + regs[i];
const options = {argv:['guest'], randomBytes:new Uint8Array(16)};

async function peer(body) {
  // The unused arm is reachable at discovery time, but need not terminate.
  // Launch the ordinary finite arm; use a private copy for budget cuts.
  const elf = await assemble(`
    xor %eax,%eax
    jz safe
    ${body}
  done:
    syscall
  safe:
    mov $37,%edi
    mov $60,%eax
    syscall`, false, false);
  const fixed = await openFixed(module);
  const saved = WebAssembly.Module;
  let binary;
  WebAssembly.Module = new Proxy(saved, {
    construct(target, args) {
      const wasm = Reflect.construct(target, args);
      if (saved.imports(wasm).some(x => x.module === 'entry')) binary = Buffer.from(args[0]);
      return wasm;
    }
  });
  try {
    assert.equal(await run(fixed(elf.bytes), () => 0, options),37);
  } finally {
    WebAssembly.Module = saved;
  }
  assert(binary);
  const table = new WebAssembly.Table({initial:4096,element:'anyfunc'});
  const memory = new WebAssembly.Memory({initial:1,maximum:1});
  new WebAssembly.Instance(new saved(binary), {entry:{
    memory, table, base:0, read() { assert.fail('unexpected memory read'); }
  }});
  return {binary,table,ram:Buffer.from(memory.buffer),symbols:elf.symbols};
}

function assembly([op,dst,src]) {
  const input = typeof src === 'bigint' ? '$' + src : name(src);
  return op + ' ' + input + ',' + name(dst);
}

function step(s, body, counter, width) {
  const i = s.i++;
  s.retired++;
  if (i === body.length + 1) {
    if (!(s.flags & 64n)) {
      s.i = 0;
      if (s.watch) s.edge = true;
    }
    return;
  }
  // The neutral cases below include a jump over unreachable padding.
  // Their exact architectural successor is the next labelled step.
  if (typeof body[i] === 'string') return;
  const dec = i === body.length;
  const [op, dst, src] = dec ? ['sub',counter,1n] : body[i];
  const w = dec ? width : 64;
  const a = BigInt.asUintN(w, s.r[dst]);
  const b = BigInt.asUintN(w, typeof src === 'bigint' ? src : s.r[src]);
  const calc = (x,y) => op === 'add' ? x+y : x-y;
  const full = calc(a,b), z = BigInt.asUintN(w, full);
  const signed = calc(BigInt.asIntN(w,a), BigInt.asIntN(w,b));
  const cf = dec ? s.flags & 1n : BigInt(full !== z);
  const pf = (z & 255n).toString(2).replaceAll('0','').length % 2 === 0;
  const af = (a ^ b ^ z) & 16n;
  const sf = BigInt.asIntN(w,z) < 0n;
  const of = signed !== BigInt.asIntN(w,z);
  s.flags = (s.flags & ~0x8d5n) | cf | (pf ? 4n : 0n) | af |
            (z === 0n ? 64n : 0n) | (sf ? 128n : 0n) | (of ? 2048n : 0n);
  s.r[dst] = z;
}

// Static single instructions charge parameter 1. A merged body alone charges
// LEFT by the exact number of operations including the terminal JNZ.
// A shared step callee returns the debit; an inlined lap stores it in LEFT.
// Independent payloads subtract trips * n; counter aliases subtract n.
function lapCount(binary, n, independent) {
  const encoded = n < 64 ? [n] : [n | 0x80,0];
  const marker = Buffer.from(independent ?
    [0x20,19,0x20,26,0xa7,0x41,...encoded,0x6c,0x6b] :
    [0x20,19,0x41,...encoded,0x6b,0x21,19]);
  let hits = 0;
  for (let at=0;(at=binary.indexOf(marker,at))!==-1;at+=marker.length) hits++;
  return hits;
}

async function cuts(body, counter, width) {
  const dec = width === 64 ? name(counter) : counter === 1 ? '%ecx' : name(counter)+'d';
  const lines = [...body.map(op=>typeof op==='string' ? op : assembly(op)),'dec '+dec,'jnz step0'];
  const n = lines.length;
  const {binary,table,ram,symbols} = await peer(lines.map((op,i)=>'step'+i+': '+op).join('\n'));
  const independent = body.every(op => typeof op === 'string' || (op[1] !== counter && op[2] !== counter));
  assert.equal(lapCount(binary,n,independent),1);
  assert.equal(lapCount(binary,n,!independent),0);
  const pc = lines.map((_,i) => symbols.get('step'+i));
  pc.push(symbols.get('done'));
  const check = ram.subarray(0,768);
  const frame=64, cpu=256;
  const seeds = [0n,1n,2n,3n,16n,0x80000000n,0xffffffffn,1n << 63n,(1n<<64n)-1n];
  for (let start=0;start<n;start++) {
    // The two initial PC slots are XOR and JZ. Interior starts, including
    // JNZ with live incoming flags, remain independently executable.
    const call = table.get(start+2);
    const residue = n-start;
    const grants = start === 0 ? Array.from({length:3*n+2},(_,j)=>j)
      : [0,1,residue-1,residue,residue+1,residue+n-1,residue+n,residue+n+1,residue+2*n+1].sort((a,b)=>a-b);
    for (const low of seeds) for (const [watch,flags] of [[0,0x202n],[0,0xed7n],[0,0x303n],[1,0x203n]]) {
      const r = Array.from({length:16},(_,i)=>BigInt.asUintN(64,BigInt(i)-low));
      r[counter] = width === 32 ? (0xbadc0ffen << 32n) | BigInt.asUintN(32,low) : low;
      const s = {r, flags, i:start, retired:0, watch, edge:false};
      check.fill(0x5a);
      check.writeUInt32LE(cpu,frame);
      check.writeUInt32LE(watch,frame+16);
      check.writeUInt32LE(1,frame+20);
      // A bare owner: a proved loop stays in the entry code.
      check.writeUInt32LE(0,frame+32);
      function publish(dst) {
        s.r.forEach((v,i)=>dst.writeBigUInt64LE(v,cpu+8*i));
        dst.writeBigUInt64LE(pc[s.i],cpu+128);
        dst.writeBigUInt64LE(s.flags,cpu+136);
        dst.writeBigUInt64LE(s.edge ? pc[n-1] : 0n,frame+24);
      }
      publish(check);
      const initial=Buffer.from(check), expected=Buffer.from(check);
      for (const grant of grants) {
        while (s.i<n && s.retired<grant && !s.edge) step(s,body,counter,width);
        initial.copy(check);
        publish(expected);
        assert.equal(call(frame,grant) >>> 0,grant-s.retired);
        assert(check.equals(expected),'GPRs, RFLAGS, PC, watch and canaries at '+[n,start,low,flags,watch,grant]);
      }
    }
  }
}

test('every static PC, exact suffix and watch cut agree with eager instruction flags',async () => {
  await cuts([['add',0,2n]],1,32);
  await cuts([['sub',15,-2147483648n]],10,64);
  await cuts([['add',8,-2147483648n]],1,32);
  await cuts([['add',0,3],['add',3,2],['add',2,8],['add',8,0]],1,32);
  await cuts([['sub',0,3],['add',3,2],['sub',2,8],['sub',8,0]],1,64);
  await cuts([['add',0,1],['sub',1,3]],1,32);
  await cuts([['sub',15,0],['add',10,10]],10,32);
  await cuts([['add',0,1],['sub',1,0]],1,64);
  await cuts([['add',1,8],['add',2,-1n]],1,64);
  await cuts(Array.from({length:62},(_,i)=>i%2 ? ['sub',8,0] : ['add',0,8]),1,32);
});

test('neutral instructions keep their PC, cut, watch and live carry without breaking the lap',async () => {
  await cuts(['nop',['add',0,3],'mov %rax,%rax',['sub',3,2],'mov %ah,%ah'],1,32);
  await cuts(['jmp step1; .byte 0x90',['sub',0,3],'jmp step3; .byte 0x90',
              ['add',3,8],'mov %cx,%cx'],1,64);
  await cuts([['add',0,1],'mov %rax,%rax',['sub',1,3],'nop'],1,32);
  for (const effect of ['mov %eax,%eax','mov %ah,%al','mov %rax,%rbx','mov (%rax),%rax']) {
    const {binary} = await peer('again: add %r8,%rax; '+effect+'; dec %ecx; jnz again');
    for (const independent of [true,false]) assert.equal(lapCount(binary,4,independent),0,effect);
  }
});

test('only a proved DEC/JNZ register chain receives a whole-lap debit',async () => {
  for (const [payload,branch] of [
      ['add $1,%eax'],['adc $1,%rax'],['sbb %rax,%rbx'],['add (%rsp),%rax'],
      ['inc %rax'],['add $1,%rax','jz'],['add $1,%rax','jne other; other: jmp']
  ]) {
    const {binary} = await peer('again: '+payload+'; dec %ecx; '+(branch??'jnz')+' again');
    for (const kind of [true,false]) assert.equal(lapCount(binary,3,kind),0);
  }
  const big='again: '+ 'add $1,%rax; '.repeat(63)+'dec %ecx; jnz again';
  const {binary} = await peer(big);
  assert.equal(lapCount(binary,65,true),1);
  assert.equal(lapCount(binary,65,false),0);
});

test('independent immediate steps share one private bulk update without dropping any PC',async () => {
  const loops=48;
  const build=op=>peer(Array.from({length:loops},(_,i)=>
    'a'+i+': '+(i%2 ? 'sub' : 'add')+' $'+(i+1)+',%rax; dec %ecx; '+op+' a'+i).join('\n'));
  const fast=await build('jnz'), control=await build('jz');
  const count=lapCount(fast.binary,3,true);
  assert.equal(lapCount(fast.binary,3,false),0);
  assert.equal(count,1);
  for (const kind of [true,false]) assert.equal(lapCount(control.binary,3,kind),0);
  // Every body runs from its own header. The same private update accepts
  // both directions and all immediate values. Retain the real last flags.
  const frame = 64, cpu = 256;
  for(let i = 0; i < loops; i++) {
    fast.ram.fill(0,0,768);
    fast.ram.writeUInt32LE(cpu,frame);
    fast.ram.writeBigUInt64LE(7n,cpu+8);
    const state = {r:[0n,7n],flags:0n,i:0,retired:0,watch:false,edge:false};
    const body = [[i%2 ? 'sub' : 'add',0,BigInt(i+1)]];
    while (state.retired < 21) step(state,body,1,32);
    assert.equal(fast.table.get(2 + 3*i)(frame,21),0);
    assert.equal(fast.ram.readBigUInt64LE(cpu),state.r[0]);
    assert.equal(fast.ram.readBigUInt64LE(cpu+8),state.r[1]);
    assert.equal(fast.ram.readBigUInt64LE(cpu+128),fast.symbols.get(i+1===loops ? 'done' : 'a'+(i+1)));
    assert.equal(fast.ram.readBigUInt64LE(cpu+136),state.flags);
  }
  for(let j=0;j<loops*3;j++) {
    assert.equal(typeof fast.table.get(2+j),'function');
    assert.equal(typeof control.table.get(2+j),'function');
  }
});

test('a store before a full ring leaves the original owner and Linux result intact',async t => {
  const elf = await assemble(`
    sub $32,%rsp
    movq $0,(%rsp)
    mov $32768,%ecx
    mov $-1,%rax
    mov $3,%ebx
  head:
    add %rcx,%rax
    sub %rax,%rbx
    add %rbx,%rax
    sub $1,%rbx
    dec %ecx
    jnz head
    pushfq
    push %rcx
    push %rbx
    push %rax
    mov $32,%edx
    mov %rsp,%rsi
    mov $1,%edi
    mov $1,%eax
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall`);
  assert.equal(elf.native.status,37);
  const image=(await open(module))(elf.bytes), fixed=(await openFixed(module))(elf.bytes);
  const direct=await openDirect(module);
  assert.deepEqual(image.bytes,fixed.bytes);
  assert.deepEqual(image.entry,fixed.entry);
  const Instance=WebAssembly.Instance;
  let owner;
  t.mock.method(WebAssembly,'Instance',function(m,imports) {
    const machine=new Instance(m,imports);
    if(machine.exports.sods_run) owner=machine.exports;
    return machine;
  });
  for (const route of [image,fixed,image.bytes,direct]) {
    const chunks=[];
    const write=(fd,b)=>{assert.equal(fd,1);chunks.push(Buffer.from(b));return b.length};
    owner=undefined;
    const exit=await (route===direct ? direct(elf.bytes,write,options) : run(route,write,options));
    assert.equal(exit,37);
    assert.deepEqual(Buffer.concat(chunks),elf.native.stdout);
    assert.equal(owner.sods_work(0),196625n);
    assert.equal(owner.sods_work(10),196625n);
  }
});

// A hosting owner advances a proved loop by its compiled lap, where the
// entry code would run every lap.
test('a proved register lap leaves the hosted entry code for its compiled lap',async t => {
  for (const body of [
    'add $3,%rax',
    'add %rcx,%rax; sub %rax,%rbx',
    'inc %edx; cmp $3,%edx; jne 1f; xor %edx,%edx; add $5,%rax; 1: test $1,%cl; jz 2f; add $7,%rax; 2: add $1,%rax',
  ]) {
    const elf = await assemble(`
      mov $1000000,%ecx
      xor %eax,%eax
      xor %ebx,%ebx
      xor %edx,%edx
    head:
      ${body}
      dec %ecx
      jnz head
      add %ebx,%eax
      mov %eax,%edi
      and $127,%edi
      mov $60,%eax
      syscall`);
    const Instance=WebAssembly.Instance;
    let owner;
    const mock=t.mock.method(WebAssembly,'Instance',function(m,imports) {
      const machine=new Instance(m,imports);
      if(machine.exports.sods_run) owner=machine.exports;
      return machine;
    });
    assert.equal(await run((await open(module))(elf.bytes),()=>0,options),elf.native.status,body);
    mock.mock.restore();
    assert(owner.sods_work(35) < 1000n,body);
    assert(owner.sods_work(9) > 1000000n,body);
  }
});
