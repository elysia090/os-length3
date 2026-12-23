// Observe the real linked compiler, then exercise its exact Wasm export at
// every authorized entry index. Use eager x86 flags, never the fast predicate.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {assemble, instantiate, module} from './support.mjs';
import {instructions} from './register-loop/shape.mjs';

const names = {0:'rax', 1:'rcx', 2:'rdx', 3:'rbx', 8:'r8', 10:'r10', 15:'r15'};
const reg = i => '%' + names[i];
const count = (0xbadc0ffen << 32n) + 40000n;
const output = `pushfq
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
syscall`;

async function capture(body, counter, {jump='jnz', native=false, linked=true} = {}) {
  const dec = counter === 1 ? '%ecx' : reg(counter) + 'd';
  const ops = [...body, 'dec ' + dec, jump + ' head'];
  const elf = await assemble(`
    movabs $${count},${reg(counter)}
    mov $-1,%rax
    mov $3,%ebx
    ${linked ? 'lea head(%rip),%r11; jmp *%r11' : ''}
  head:
    ${ops.map((op,i) => 'step' + i + ': ' + op).join('\n')}
  done:
    ${output}`, false, native);
  const chunks = [];
  const owner = instantiate(module, (_,bytes) => {
    chunks.push(Buffer.from(bytes));
    return bytes.length;
  });
  owner.load(elf.bytes);
  if (linked) {
    owner.linkedEntries();
    assert.equal(owner.run(5).code, 0);
  }
  // A truncated speculative prefix is not a loop. The linked owner can
  // wait for an actual backedge rather than installing a partial body.
  let offer = owner.run(linked ? 1 : 16000);
  if (linked && offer.code === 0) {
    assert.equal(owner.work().retired, 6n);
    assert.equal(owner.work().compiledRetired, 0n);
    offer = owner.run(16000);
    assert.equal((owner.work().retired - 5n) % BigInt(ops.length), 0n);
  }
  assert.equal(offer.code, 6);
  const head = elf.symbols.get('head');
  assert.equal(offer.pc, head);
  const offsets = ops.map((_,i) => elf.symbols.get('step' + i) - head);
  offsets.push(elf.symbols.get('done') - head);
  return {owner, elf, chunks, offsets, raw:owner.pendingModule()};
}

function assembleOp([op, dst, src]) {
  if (op === 'inc') return 'inc ' + reg(dst);
  const input = typeof src === 'bigint' ? '$' + src : reg(src);
  return op + ' ' + input + ',' + reg(dst);
}

function step(s, body, counter, offsets) {
  const i = s.i++;
  s.retired++;
  s.last = s.base + offsets[i];
  if (i === body.length + 1) {
    if (!(s.flags & 64n)) s.i = 0;
    return;
  }
  if (typeof body[i] === 'string') return; // neutral; next labelled PC includes any skipped bytes
  const dec = i === body.length;
  const [op, dst, src] = dec ? ['sub',counter,1n] : body[i];
  const w = dec ? 32 : 64;
  const a = BigInt.asUintN(w, s.r[dst]);
  const b = BigInt.asUintN(w, typeof src === 'bigint' ? src : s.r[src]);
  const calc = (x,y) => op === 'sub' ? x-y : x+y;
  const full = calc(a,b), z = BigInt.asUintN(w, full);
  const signed = calc(BigInt.asIntN(w,a), BigInt.asIntN(w,b));
  const cf = dec || op === 'inc' ? s.flags & 1n : BigInt(full !== z);
  const pf = (z & 255n).toString(2).replaceAll('0','').length % 2 === 0;
  const af = (a ^ b ^ z) & 16n;
  const sf = BigInt.asIntN(w,z) < 0n;
  const of = signed !== BigInt.asIntN(w,z);
  s.flags = (s.flags & ~0x8d5n) | cf | (pf ? 4n : 0n) | af |
            (z === 0n ? 64n : 0n) | (sf ? 128n : 0n) | (of ? 2048n : 0n);
  s.r[dst] = z;
}

async function cuts(body, counter, linked = true, long = false, polynomial = false) {
  const {raw, offsets} = await capture(body.map(op=>typeof op==='string' ? op : assembleOp(op)), counter, {linked});
  const n = body.length + 2;
  const memory = new WebAssembly.Memory({initial:1, maximum:1});
  const {run,resume} = new WebAssembly.Instance(new WebAssembly.Module(raw), {engine:{memory}}).exports;
  assert.equal(resume, run);
  const {operations, tables} = instructions(raw);
  assert.deepEqual(tables, [n], 'only a cursor selects the first operation');
  {
    const select = operations.findIndex(i => i.op === 0x0e);
    assert.deepEqual(operations.slice(select-4, select).map(i => i.op), [0x20, 0x45, 0x0d, 0x20],
      'header starts skip the interior selector');
    assert.equal(operations[select-2].immediate, 0);
    assert.equal(operations[select-4].immediate, operations[select-1].immediate);
  }
  const independent = body.every(op => typeof op === 'string' || (op[1] !== counter && op[2] !== counter));
  const singleStep = independent && body.length === 1 && typeof body[0][2] === 'bigint';
  assert.equal(operations.filter(i => i.op === 0x03).length, singleStep ? 1 : 2, 'whole laps and the guest backedge');
  // A read-only counter needs a certificate before one trip quotient and debit.
  const polynomialBranch = operations.some((op, i) => op.op === 0x56 &&
    operations[i-1]?.op === 0x42 && operations[i-2]?.op === 0x20 &&
    operations[i-2]?.immediate === 26 && operations[i+1]?.op === 0x04);
  assert.equal(polynomialBranch, polynomial, 'the certified polynomial branch must be emitted');
  const counted = independent || polynomial;
  assert.equal(operations.filter(i => i.op === 0x6e).length, Number(counted));
  assert.equal(operations.filter(i => i.op === 0x6c).length, Number(counted));
  if (long) assert(operations.some(i => i.op === 0x7e), 'emitted counted arithmetic');
  if (!counted) assert(!operations.some(i => i.op === 0x7e), 'unproved loops keep real laps');
  assert.equal(run(-1,0), 0);
  const ram = Buffer.from(memory.buffer), frame = 64, cpu = 256;
  const seeds = [0n,1n,2n,3n,4n,5n,6n,7n,8n,15n,16n,0x7fffffffn,0x80000000n,0xffffffffn];
  for (let start = 0; start < n; start++) {
    const residue = n-start;
    const grants = start === 0 ? Array.from({length:8*n+2}, (_,i) => i)
      : [0,1,residue-1,residue,residue+1,residue+n-1,residue+n,residue+n+1].sort((a,b)=>a-b);
    if (long) grants.push(8191,8192,8193);
    for (const [j,low] of (long ? [0n, 1n, 641n, 642n, 646n, 1400n, 0x80000000n] : seeds).entries()) for (const flags of [0x202n,0xed7n,0x303n]) {
      const base = j % 2 ? 0x555578001000n : 0x403000n;
      const r = Array.from({length:16}, (_,i) => BigInt.asUintN(64, BigInt(i)-low));
      r[counter] = (0xbadc0ffen << 32n) | low;
      const s = {r, flags, base, i:start, last:base-13n, retired:0};
      ram.fill(0x5a);
      ram.writeUInt32LE(cpu, frame);
      ram.writeBigUInt64LE((offsets[start] << 32n) | BigInt(start), frame+8);
      const publish = bytes => {
        s.r.forEach((v,i) => bytes.writeBigUInt64LE(v,cpu+8*i));
        bytes.writeBigUInt64LE(s.flags,cpu+136);
        bytes.writeBigUInt64LE(base+offsets[s.i],cpu+128);
        bytes.writeBigUInt64LE(s.last,frame+16);
      };
      publish(ram);
      const initial = Buffer.from(ram), expected = Buffer.from(ram);
      for (const grant of grants) {
        while (s.retired < grant && s.i < n) step(s,body,counter,offsets);
        initial.copy(ram);
        publish(expected);
        assert.equal(run(frame,grant) >>> 0, s.retired);
        assert(ram.equals(expected), 'GPRs, flags, PC, LAST and canaries at '+[n,start,low,flags,grant]);
      }
    }
  }
}

test('DEC r32 zeroes the high half only at DEC; all cuts keep the prior 64-bit carry', async () => {
  await cuts([['add',0,2n]], 1);
  await cuts([['inc',0,1n]], 1);
  await cuts([['add',0,-1n]], 1, false);
  await cuts([['sub',0,-1n]], 1, false);
  await cuts([['add',0,3], ['add',3,2], ['add',2,8], ['add',8,0]], 1);
  await cuts([['sub',3,2], ['sub',0,1]], 1, true, true, true);
  await cuts([['add',1,0], ['sub',3,2]], 1);
  await cuts([['add',0,1], ['sub',1,3]], 1);
  await cuts([['sub',0,-1n], ['add',10,10]], 10);
  await cuts([['sub',15,0], ['add',2,8], ['sub',3,15]], 15);
  await cuts(Array.from({length:62}, (_,i) => i%2 ? ['sub',8,0] : ['add',0,8]), 1);
  await cuts(Array(4).fill(['add',0,2n]), 1, false, true, true);
});

test('a short grant after a leading neutral step still observes the preceding DEC flags', async () => {
  for (const linked of [true,false]) {
    await cuts(['nop',['add',0,3],'mov %rax,%rax',['sub',3,0],'mov %ah,%ah'],1,linked);
    await cuts(['mov %rcx,%rcx',['add',0,3],'nop',['sub',3,0]],1,linked);
    await cuts(['jmp step1; .byte 0x90',['add',0,3],['sub',3,0]],1,linked);
  }
});

test('incompatible widths, conditions and carry chains never prepay a countdown', async () => {
  for (const [body,jump] of [[[]], [['add $1,%eax']], [['adc $1,%rax']], [['sbb %rax,%rbx']],
                              [['inc %rax','add %rcx,%rax']], [['add $1,%rax'],'jz']]) {
    const {raw} = await capture(body,1,{jump});
    const {operations, tables} = instructions(raw);
    assert.deepEqual(tables, [body.length + 2]);
    assert.equal(operations.filter(o => o.op === 0x03).length, 1);
  }
});

test('a linked interior cut reaches the same real header and agrees with Linux', async () => {
  const body = ['add %rcx,%rax', 'sub %rax,%rbx', 'add %rbx,%rax', 'sub $1,%rbx'];
  const {owner, elf, chunks} = await capture(body,1,{native:true});
  assert.equal(elf.native.status,37);
  assert.equal(elf.native.stdout.length,32);
  assert.equal(await owner.compilePending(),true);
  const version = owner.entry(elf.symbols.get('head'));
  const end = 5n + 40000n * 6n;
  const grants = [0,1,2,3,4,5,6,8191,8192,8193];
  let done = 5n, calls = 0n;
  for (const grant of [...grants, Number(end-5n)-grants.reduce((a,b)=>a+b,0)]) {
    assert.equal(owner.run(grant).code,0);
    done += BigInt(grant);
    if (grant) calls++;
    const w = owner.work();
    assert.equal(w.retired, done);
    assert.equal(w.units, done);
    assert.equal(w.compiledRetired, done-5n);
    assert.equal(w.compiledEntries, calls);
    assert.deepEqual(owner.entry(elf.symbols.get('head')),version);
  }
  assert.equal(owner.context().pc,elf.symbols.get('done'));
  assert.equal(owner.run(100).exit,37);
  assert.deepEqual(Buffer.concat(chunks),elf.native.stdout);
});


test('affine powers preserve exact flags, cursor, and wrap including a short tail', async () => {
  await cuts([['add',0,3], ['add',3,2], ['add',2,8], ['add',8,0]], 1, true, true);
  await cuts([['sub',0,3], ['add',3,3], ['add',2,-23n], ['sub',3,2]], 1, true, true);
  await cuts([['add',0,3], ['sub',3,8], ['add',8,5n], ['sub',8,0]], 1, false, true);
});

test('an unlinked register loop keeps its owner and compiled version across every interior cut', async () => {
  const body = Array.from({length:62}, (_,i) => i%2 ? 'sub %r8,%rax' : 'add %rax,%r8');
  const {owner,elf,chunks,offsets} = await capture(body,1,{native:true,linked:false});
  assert.equal(elf.native.status,37);
  assert.equal(await owner.compilePending(),true);
  const head = elf.symbols.get('head');
  const version = owner.entry(head), start = owner.work();
  assert.notEqual(version.artifact,0n);
  const end = 3n + 40000n * 64n;
  const grants = [1,0,64,63,65,8192,8191,8193];
  grants.push(Number(end - start.retired) - grants.reduce((a,b) => a+b,0));
  for (const grant of grants) {
    const before = owner.work();
    assert.equal(owner.run(grant).code,0);
    const w = owner.work();
    assert.equal(w.retired - before.retired, BigInt(grant));
    assert.equal(w.units - before.units, BigInt(grant));
    assert.equal(w.compiledRetired - before.compiledRetired, BigInt(grant));
    assert.equal(w.compiledEntries - before.compiledEntries, BigInt(grant !== 0));
    assert.equal(w.placementHits, start.placementHits);
    assert.equal(w.decoded, start.decoded);
    assert.deepEqual(owner.entry(head), version);
    const next = w.retired === end ? 64 : Number((w.retired - 3n) % 64n);
    assert.equal(owner.context().pc, head + offsets[next]);
  }
  assert.equal(owner.run(100).exit,37);
  assert.deepEqual(Buffer.concat(chunks),elf.native.stdout);
});

test('an unlinked interior cut is not authority for a new owner at the same PC', async () => {
  const body = ['add %rax,%r8','sub %r8,%rax','add %rbx,%rax','sub $1,%rbx'];
  const {owner,elf,chunks} = await capture(body,1,{linked:false});
  assert.equal(await owner.compilePending(),true);
  assert.equal(owner.run(1).code,0);
  const head = elf.symbols.get('head'), cut = elf.symbols.get('step1');
  assert.equal(owner.context().pc,cut);
  assert.notEqual(owner.entry(head).artifact,0n);
  const replacement = await assemble(`
    movabs $${count},%rcx
    mov $-1,%rax
    mov $3,%ebx
  head: add %rax,%r8
  next: sub $7,%rbx
    ${output}`,false,true);
  assert.equal(replacement.symbols.get('head'),head);
  assert.equal(replacement.symbols.get('next'),cut);
  assert.equal(replacement.native.status,37);
  owner.load(replacement.bytes);
  assert.equal(owner.resources().loopSlots,0);
  assert.equal(owner.entry(head).artifact,0n);
  assert.equal(owner.run(4).code,0);
  assert.equal(owner.context().pc,cut);
  assert.equal(owner.run(100).exit,37);
  assert.deepEqual(Buffer.concat(chunks),replacement.native.stdout);
  assert.equal(owner.work().compiledRetired,0n);
});

test('a witnessed whole register lap spans both speculative and recipe boundaries', async () => {
  const ring = ['add %rbx,%rax','add %rdx,%rbx','add %r8,%rdx','add %rax,%r8'];
  for (const n of [65, 128, 129]) for (const linked of [true,false]) {
    const body = Array.from({length:n-2}, (_,i) => ring[i % ring.length]);
    // Jump over a byte which is not part of the authorized guest chain.
    if (n === 128) body[4] = 'jmp step5; .byte 0x90';
    const {owner, elf, chunks, offsets, raw} = await capture(body,1,{native:true,linked});
    assert.equal(elf.native.status,37);
    const {operations,tables} = instructions(raw);
    assert.deepEqual(tables,[n]);
    assert.equal(operations.filter(i => i.op === 0x6e).length,1);
    assert.equal(operations.filter(i => i.op === 0x6c).length,1);
    assert.equal(await owner.compilePending(),true);
    const head = elf.symbols.get('head'), version = owner.entry(head);
    const initial = owner.work(), setup = linked ? 5n : 3n;
    const end = setup + 40000n * BigInt(n);
    const grants = [1,0,n-1,5,n,n+1,2*n-1];
    grants.push(Number(end - initial.retired) - grants.reduce((a,b) => a+b,0));
    for (const grant of grants) {
      const before = owner.work();
      assert.equal(owner.run(grant).code,0);
      const w = owner.work();
      assert.equal(w.retired - before.retired, BigInt(grant));
      assert.equal(w.units - before.units, BigInt(grant));
      assert.equal(w.compiledRetired - before.compiledRetired, BigInt(grant));
      assert.equal(w.compiledEntries - before.compiledEntries, BigInt(grant !== 0));
      assert.equal(w.placementHits,initial.placementHits);
      assert.equal(w.decoded,initial.decoded);
      assert.deepEqual(owner.entry(head),version);
      const next = w.retired === end ? n : Number((w.retired - setup) % BigInt(n));
      assert.equal(owner.context().pc,head + offsets[next]);
    }
    assert.equal(owner.run(100).exit,37);
    assert.deepEqual(Buffer.concat(chunks),elf.native.stdout);
  }
});
