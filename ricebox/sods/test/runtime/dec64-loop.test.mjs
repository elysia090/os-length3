// Observe the real owner and then the very same generated module at grants
// and register states that would be impractical to reach through promotion.
import assert from 'node:assert/strict';
import {test} from 'node:test';

import {assemble, instantiate, module} from './support.mjs';
import {instructions} from './register-loop/shape.mjs';

const ring = ['add %rbx,%rax', 'add %rdx,%rbx', 'add %r8,%rdx', 'add %rax,%r8'];
const regs = {rax:0, rcx:1, rdx:2, rbx:3, r8:8, r10:10, r11:11};
const uint = v => BigInt.asUintN(64, v);
const sint = v => BigInt.asIntN(64, v);
const high = 1n << 63n, max = 2n * high - 1n;

async function capture(body, {jump='jnz', dec='dec %rcx', count=40000, native=false} = {}) {
  const ops = [...body, dec, jump + ' head'];
  const elf = await assemble(`
    mov $-1,%rax
    mov $3,%ebx
    mov $5,%edx
    mov $7,%r8d
    mov $0,%r10d
    mov $${count},%ecx
  head:
    ${ops.map((op,i) => 'step' + i + ': ' + op).join('\n')}
  done:
    pushfq
    push %rcx
    push %r8
    push %rdx
    push %rbx
    push %rax
    mov $48,%edx
    mov %rsp,%rsi
    mov $1,%edi
    mov $1,%eax
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall`, false, native);
  const chunks = [], engine = instantiate(module, (_,b) => {
    chunks.push(Buffer.from(b));
    return b.length;
  });
  engine.load(elf.bytes);
  const stop = engine.run(16000);
  assert.equal(stop.code, 6);
  const head = elf.symbols.get('head');
  assert.equal(stop.pc, head);
  const pcs = ops.map((_,i) => elf.symbols.get('step' + i));
  pcs.push(elf.symbols.get('done'));
  return {raw:engine.pendingModule(), engine, chunks, elf, ops, offsets:pcs.map(x => x-head)};
}

// An eager x86 oracle. Never use the candidate's flag liveness or loop count.
function advance(s, ops, offsets) {
  const i = s.index;
  s.last = s.base + offsets[i];
  if (i === ops.length - 1) {
    s.index = s.flags & 64n ? i+1 : 0;
  } else {
    const [op, a, b] = ops[i].split(/[ ,]+/);
    const unary = op === 'inc' || op === 'dec';
    const add = op === 'add' || op === 'adc' || op === 'inc';
    const carry = op === 'adc' || op === 'sbb' ? s.flags & 1n : 0n;
    const dst = regs[(unary ? a : b).slice(1)];
    const x = s.gpr[dst], y = unary ? 1n : a[0] === '$' ? uint(BigInt(a.slice(1))) : s.gpr[regs[a.slice(1)]];
    const wide = add ? x + y + carry : x - y - carry, z = uint(wide);
    const signed = add ? sint(x) + sint(y) + carry : sint(x) - sint(y) - carry;
    const cf = unary ? (s.flags & 1n) : BigInt(wide < 0n || wide > max);
    const pf = (z & 255n).toString(2).replaceAll('0','').length % 2 === 0;
    const af = add ? x%16n + y%16n + carry >= 16n : x%16n < y%16n + carry;
    s.flags = (s.flags & ~0x8d5n) | cf | (pf ? 4n : 0n) | (af ? 16n : 0n) |
      (z === 0n ? 64n : 0n) | (z >= high ? 128n : 0n) |
      (signed < -high || signed >= high ? 2048n : 0n);
    if (op !== 'cmp') s.gpr[dst] = z;
    s.index++;
  }
  s.retired++;
}

function checkCuts({raw,ops,offsets}, carryChain=false, polynomial=false) {
  const memory = new WebAssembly.Memory({initial:1, maximum:1});
  const {run} = new WebAssembly.Instance(new WebAssembly.Module(raw), {engine:{memory}}).exports;
  assert.deepEqual(instructions(raw).tables, [ops.length]);
  const ins = instructions(raw).operations;
  const independent = !carryChain && !ops.slice(0,-2).some(line => line.includes('%rcx'));
  assert.equal(ins.filter(i => i.op === 0x03).length, 2, 'whole laps and the guest backedge');
  // A read-only counter needs a certificate before one trip quotient and debit.
  const polynomialBranch = ins.some((op, i) => op.op === 0x56 &&
    ins[i-1]?.op === 0x42 && ins[i-2]?.op === 0x20 &&
    ins[i-2]?.immediate === 26 && ins[i+1]?.op === 0x04);
  assert.equal(polynomialBranch, polynomial, 'the certified polynomial branch must be emitted');
  const counted = independent || polynomial;
  assert.equal(ins.filter(i => i.op === 0x6e).length, Number(counted));
  assert.equal(ins.filter(i => i.op === 0x6c).length, Number(counted));
  if (!counted) assert(!ins.some(i => i.op === 0x7e), 'unproved loops keep real laps');
  const frame = 64, cpu = 256, ram = Buffer.from(memory.buffer);
  assert.equal(run(-1,0), 0, 'zero grant reads no frame');
  const values = [0n,1n,2n,high-1n,high,max,15n,16n,3n,4n,5n,6n,7n,8n];
  for (let start=0; start<ops.length; start++) {
    const left = ops.length - start, n = ops.length;
    const grants = start === 0 ? Array.from({length:8*n+2},(_,i) => i) :
      [0,1,left-1,left,left+1,left+n-1,left+n,left+n+1].sort((a,b) => a-b);
    for (const [j,counter] of values.entries())
    for (const flags of [0x202n, 0xed7n, 0x303n]) {
      const base = j % 2 ? 0x555578001000n : 0x403000n;
      const gpr = Array.from({length:16}, (_,i) => values[(i+j)%values.length]);
      gpr[1] = counter;
      const s = {gpr:[...gpr],flags,base,index:start,last:base-29n,retired:0};
      ram.fill(0x59);
      ram.writeUInt32LE(cpu, frame);
      ram.writeBigUInt64LE(offsets[start]<<32n | BigInt(start),frame+8);
      ram.writeBigUInt64LE(s.last,frame+16);
      gpr.forEach((v,i) => ram.writeBigUInt64LE(v,cpu+i*8));
      ram.writeBigUInt64LE(base+offsets[start],cpu+128);
      ram.writeBigUInt64LE(flags,cpu+136);
      const initial = Buffer.from(ram), expected = Buffer.from(ram);
      for (const grant of grants) {
        while (s.retired < grant && s.index < ops.length) advance(s,ops,offsets);
        initial.copy(ram);
        s.gpr.forEach((v,i) => expected.writeBigUInt64LE(v,cpu+i*8));
        expected.writeBigUInt64LE(s.base+offsets[s.index],cpu+128);
        expected.writeBigUInt64LE(s.flags,cpu+136);
        expected.writeBigUInt64LE(s.last,frame+16);
        assert.equal(run(frame,grant) >>> 0, s.retired);
        assert(ram.equals(expected), 'full frame, flags, PC, LAST and canaries at '+[start,grant]);
      }
    }
  }
}

test('full and short JNZ grants preserve last carry, aliases and relocated exits', async () => {
  for (const body of [
    ring, ['add %rcx,%rcx'],
    ['sub %r10,%rcx'], ['add $1,%rcx'],

  ]) checkCuts(await capture(body));
  checkCuts(await capture(['sub $-1,%r11','sub %rcx,%r10']), false, true);
  checkCuts(await capture(Array.from({length:62}, (_,i) => i%2 ? 'sub %rax,%r11' : 'add %r11,%r10')), false, true);
});

test('uncertified countdowns do not prepay full laps', async () => {
  for (const [first,options,counted] of [
    ['add $1,%rax',{},true], ['adc $1,%rax'], ['sbb $1,%rax'], ['inc %rax',{},true],
    ['add %ebx,%eax',{dec:'dec %ecx'}], ['add $1,%rcx',{jump:'jz',count:0}],
  ]) {
    const {raw} = await capture([first],options);
    const ins = instructions(raw).operations;
    // Qword carry chains use an exact suffix plus the whole-lap loop;
    // they cannot divide the budget by a proof that ignores carry.
    const chain = !counted && options?.dec !== 'dec %ecx';
    assert.equal(ins.filter(i => i.op === 0x03).length,chain ? 2 : 1,first);
    assert.deepEqual(instructions(raw).tables,[3]);
    assert.equal(ins.filter(i => i.op === 0x6e).length,counted ? 1 : 0,first);
  }
});

test('dependent register ring resumes each interior cut and agrees with native Linux',async () => {
  const {engine, chunks, elf} = await capture(ring,{native:true});
  assert.equal(elf.native.status,37);
  assert.equal(elf.native.stdout.length,48);
  assert.equal(await engine.compilePending(),true);
  const end = 6n + 6n*40000n;
  for (const grant of [0,1,5,2,4,3,3,4,2,5,1,6,8191,8192,8193]) {
    const before = engine.work();
    assert.equal(engine.run(grant).code,0);
    const after = engine.work();
    assert.equal(after.retired-before.retired,BigInt(grant));
    assert.equal(after.units-before.units,BigInt(grant));
    assert.equal(after.compiledRetired-before.compiledRetired,BigInt(grant));
  }
  assert.equal(engine.run(Number(end-engine.work().retired)).code,0);
  assert.equal(engine.work().retired,end);
  assert.equal(engine.work().units,end);
  assert.equal(engine.context().pc,elf.symbols.get('done'));
  assert(engine.work().compiledRetired > 200000n);
  assert.equal(engine.run(100).exit,37);
  assert.deepEqual(Buffer.concat(chunks),elf.native.stdout);
});

test('the Direct Qword countdown retains its compiled owner across interior grants', async () => {
  const {createElfRunner} = await import('../../src/index.mjs');
  const {readFile} = await import('node:fs/promises');
  const compiler = await readFile(process.env.SODS_WASM);
  const launch = await createElfRunner(compiler);
  const f = await assemble(`
    mov $1,%rax; mov $2,%rbx; mov $3,%rdx; mov $4,%r8
    mov $40000,%rcx
  head:
    ${ring.join('; ')}
    dec %rcx; jnz head
    pushfq; push %rcx; push %r8; push %rdx; push %rbx; push %rax
    mov $1,%eax; mov $1,%edi; mov %rsp,%rsi; mov $48,%edx; syscall
    mov $37,%edi; mov $60,%eax; syscall
  `);
  const Instance = WebAssembly.Instance;
  let owner, bound = false, cuts = 0;
  WebAssembly.Instance = function (...args) {
    const instance = new Instance(...args);
    const e = instance.exports;
    if (!e.sods_run_snapshot) return instance;
    owner = e;
    return {exports: {...e,
      sods_bind_cursor(...args) {
        const accepted = e.sods_bind_cursor(...args);
        if (accepted === 1) bound = true;
        return accepted;
      },
      sods_run_snapshot(grant, ...args) {
        if (bound && grant > 0 && cuts < 12) {
          const sequence = [7, 1, 5, 2, 4, 3];
          return e.sods_run_snapshot(Math.min(grant, sequence[cuts++ % sequence.length]), ...args);
        }
        return e.sods_run_snapshot(grant, ...args);
      }
    }};
  };
  try {
    const writes = [];
    assert.equal(await launch(f.bytes, (fd, data) => {
      assert.equal(fd, 1);
      writes.push(Buffer.from(data));
      return data.length;
    }, {randomBytes: new Uint8Array(16)}), 37);
    assert.equal(f.native.status, 37);
    assert.deepEqual(writes, [f.native.stdout]);
    assert.equal(cuts, 12);
    assert.equal(owner.sods_work(10), 240019n);
    assert.equal(owner.sods_work(0), 240019n);
    assert(owner.sods_work(9) > 239000n, 'the dynamically bound body resumed after interior cuts');
  } finally {
    WebAssembly.Instance = Instance;
  }
});

test('ADC, SBB, CMP and carry-preserving operations publish the exact flags at every cursor', async () => {
  for (const body of [
    ['adc $-1,%rax','sbb %rax,%rdx','inc %rbx','adc %rbx,%r8'],
    ['cmp %rax,%rdx','inc %r8','dec %rbx','sbb %rdx,%r8'],
    ['add %rdx,%rax','adc %rax,%rax','sub %rbx,%r8','sbb %r8,%r8'],
    Array.from({length:62}, (_,i) => i%2 ? 'sbb %r8,%rax' : 'adc %rax,%r8'),
  ]) checkCuts(await capture(body), true);
});

test('a cut Qword carry chain stays in one bound version through the actual JNZ', async () => {
  const body = Array.from({length:62}, (_,i) => i%2 ? 'sbb %r8,%rax' : 'adc %rax,%r8');
  const {engine,elf,chunks,offsets,ops} = await capture(body,{native:true});
  assert.equal(elf.native.status,37);
  assert.equal(await engine.compilePending(),true);
  const head = elf.symbols.get('head'), version = engine.entry(head);
  const end = 6n + 64n*40000n;
  const initial = engine.context();
  const expected = {gpr:[...initial.gpr],flags:initial.rflags,base:head,index:0,retired:0};
  const grants = [...Array(ops.length).fill(1),1,0,64,64,63,1,65,8191,8192,8193];
  grants.push(Number(end-engine.work().retired)-grants.reduce((a,b)=>a+b,0));
  for (const grant of grants) {
    const w = engine.work();
    assert.equal(engine.run(grant).code,0);
    const after = engine.work();
    assert.equal(after.retired-w.retired,BigInt(grant));
    assert.equal(after.units-w.units,BigInt(grant));
    assert.equal(after.compiledRetired-w.compiledRetired,BigInt(grant));
    assert.equal(after.compiledEntries-w.compiledEntries,BigInt(grant!==0));
    assert.equal(after.placementHits,w.placementHits);
    assert.equal(after.decoded,w.decoded);
    assert.deepEqual(engine.entry(head),version);
    const next = after.retired === end ? 64 : Number((after.retired-6n)%64n);
    const context = engine.context();
    assert.equal(context.pc,head+offsets[next]);
    if (after.retired !== end) {
      for (let i=0; i<grant; i++) advance(expected,ops,offsets);
      assert.deepEqual(context.gpr,expected.gpr);
      assert.equal(context.rflags,expected.flags);
    }
  }
  assert.equal(engine.run(100).exit,37);
  assert.deepEqual(Buffer.concat(chunks),elf.native.stdout);
});
