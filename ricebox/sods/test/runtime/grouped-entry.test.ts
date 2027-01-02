import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtemp, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test, type TestContext} from 'node:test';
import {open, openDirect, openFixed, run} from '../../src/sdk/index.ts';
import {assemble, module, type Fixture} from './support.ts';
import {isDirect, mockInstance, wasmMemory, wasmNumber, wasmTable, wasmVoid, wasmWord} from './startup-observation.ts';

type DirectLaunch = Awaited<ReturnType<typeof openDirect>>;
type GuestFixture = Fixture;
interface Cut {
  readonly budget: number;
  readonly stop: number;
  readonly pc: bigint;
  readonly retired: bigint;
  readonly units: bigint;
  readonly flags: bigint;
  readonly fault: bigint;
  readonly entries: bigint;
  readonly entryRetired: bigint;
  readonly tierRetired: bigint;
  readonly gpr: readonly bigint[];
}
const writeAndExit = [
  'jne wrong',
  'push %r12',
  'mov %rsp,%rsi',
  'mov $8,%edx',
  'mov $1,%edi',
  'mov $1,%eax',
  'syscall',
  'mov $37,%edi',
  'mov $60,%eax',
  'syscall',
  'wrong:',
  'mov $89,%edi',
  'mov $60,%eax',
  'syscall',
].join('\n');

async function observed(t: TestContext, launch: DirectLaunch, fixture: GuestFixture, grant: number): Promise<Cut> {
  let cut: Cut | undefined;
  const output: Buffer[] = [];
  const instanceMock=mockInstance(t,(_module, imports, instantiate)=>{
    assert.equal(imports?.entry?.memory instanceof WebAssembly.Memory,false,
      'Direct must never instantiate the portable entry peer');
    const instance=instantiate();
    const e=instance.exports;
    if (!isDirect(e)) return instance;
    return {exports:{...e,
      sods_entry_packet() { assert.fail('Direct must not read a startup packet'); },
      sods_entry_bind() { assert.fail('Direct must not bind a portable entry'); },
      sods_entry_work(index: number) { return index === 0 ? grant : wasmNumber(e,'sods_entry_work',index); },
      sods_run_snapshot(budget: number, cooperative: number, writer: number) {
        const stop=wasmNumber(e,'sods_run_snapshot',budget,cooperative,writer);
        cut ??= {
          budget,stop,pc:wasmWord(e,'sods_pc'),retired:wasmWord(e,'sods_work',0),units:wasmWord(e,'sods_work',10),
          flags:wasmWord(e,'sods_flags'),fault:wasmWord(e,'sods_fault_address'),
          entries:wasmWord(e,'sods_work',34),entryRetired:wasmWord(e,'sods_work',35),
          tierRetired:wasmWord(e,'sods_work',9),
          gpr:Array.from({length:16},(_,i)=>wasmWord(e,'sods_register',i)),
        };
        return stop;
      },
    }};
  });
  try {
    const exit=await launch(fixture.bytes,(fd: number,bytes: Uint8Array)=>{
      assert.equal(fd,1);
      output.push(Buffer.from(bytes));
      return bytes.length;
    },{argv:['guest'],env:[],randomBytes:new Uint8Array(16)});
    assert.equal(exit,37);
    assert.deepEqual(Buffer.concat(output),fixture.native.stdout);
    assert(cut,'expected the real bounded grant');
    return cut;
  } finally {
    instanceMock.mock.restore();
  }
}

test('portable Fixed entry peers bind across the ULEB function-count boundary', async t => {
  const fixed = await openFixed(module);
  const make = (count: number) => assemble([
    'jmp start', '.balign 64', 'start:',
    `.rept ${count}`, 'mov $78,%r11', '.endr',
    'mov $1,%eax', 'mov $1,%edi', 'mov %rsp,%rsi', 'mov $1,%edx', 'syscall',
    'mov $60,%eax', 'mov $37,%edi', 'syscall',
  ].join('\n'));
  const setup=fixed((await make(0)).bytes).entry;
  assert(setup,'expected the Fixed entry object');
  const overhead=setup.emitted;
  for (const count of [127, 128]) {
    const fixture = await make(count - overhead);
    const image = fixed(fixture.bytes);
    assert(image.entry,'expected the Fixed entry object');
    assert.equal(image.entry.emitted,count);
    let physical = 0;
    const instanceMock=mockInstance(t,(_module, imports, instantiate)=>{
      const entry=imports?.entry;
      if (entry) {
        assert(entry.table instanceof WebAssembly.Table);
        assert(typeof entry.base === 'number');
        physical += entry.table.length - entry.base;
      }
      return instantiate();
    });
    const output: Buffer[] = [];
    try {
      assert.equal(await run(image,(fd: number,bytes: Uint8Array) => {
        assert.equal(fd, 1); output.push(Buffer.from(bytes)); return bytes.length;
      }, {argv:['guest'], env:[], randomBytes:new Uint8Array(16)}), fixture.native.status);
      assert.deepEqual(Buffer.concat(output), fixture.native.stdout);
      assert.equal(physical,count);
    } finally {
      instanceMock.mock.restore();
    }
  }
});

test('Direct groups live arithmetic and resumes at every checked budget cut', async t => {
  const fixture = await assemble([
    'jmp init', '.balign 32', 'init:', 'xor %r12d,%r12d',
    'first_add:', '.rept 5', 'add $1,%r12d', '.endr',
    'compare:', 'cmp $5,%r12d', 'after_compare:', writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  for (const [grant, label, result, flags] of [
    [1, 'init', 0n, 0n],
    [2, 'first_add', 0n, 0x44n],
    [7, 'compare', 5n, 0x04n],
    [8, 'after_compare', 5n, 0x44n],
  ] as const) {
    const cut = await observed(t,launch, fixture, grant);
    assert.equal(cut.entryRetired, BigInt(Math.max(0, grant - 2)));
    assert.equal(cut.tierRetired, 0n);
    assert.equal(cut.budget, grant);
    assert.equal(cut.stop, 0);
    assert.equal(cut.retired, BigInt(grant));
    assert.equal(cut.pc, fixture.symbols.get(label));
    assert.equal(cut.gpr[12], result);
    assert.equal(cut.flags & 0x8d5n, flags);
  }
});

test('a reachable side entrance preserves the actual Direct instruction cut', async t => {
  const fixture = await assemble([
    'jmp init', '.balign 32', 'init:', 'xor %r12d,%r12d',
    'test %r12d,%r12d', 'jne join', 'add $4,%r12d',
    'join:', 'cmp $4,%r12d', 'joined:', writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  for (const [grant, label] of [[5, 'join'], [6, 'joined']] as const) {
    const cut = await observed(t,launch, fixture, grant);
    assert.equal(cut.stop, 0);
    assert.equal(cut.pc, fixture.symbols.get(label));
    assert.equal(cut.gpr[12], 4n);
    assert.equal(cut.retired, BigInt(grant));
    assert.equal(cut.units, cut.retired);
  }
});

test('Direct uses the precise owner-local effect at an ungrouped start', async t => {
  const fixture = await assemble([
    'cmc', 'xor %r12d,%r12d', 'cmp $0,%r12d', writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  const cut = await observed(t,launch, fixture, 1);
  const start=fixture.symbols.get('_start');
  assert(start !== undefined);
  assert.equal(cut.pc,start + 1n);
  assert.equal(cut.retired, 1n);
  assert.equal(cut.flags & 1n, 1n);
});

test('Direct retires the actual indirect register cycle through the terminal JZ in one grant', async t => {
  const length = 4080, laps = 4096;
  const fixture = await assemble([
    'jmp init', '.balign 32', 'init:', `mov $${laps},%r11d`, 'xor %r12d,%r12d',
    'lea head(%rip),%r10', 'head:', `.rept ${length}`, 'add $1,%r12d', '.endr',
    'dec %r11d', 'jz end', 'jmp *%r10', 'end:', `cmp $${length * laps},%r12d`, writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  const grant = 4 + laps * (length + 3) - 1;
  const cut = await observed(t,launch, fixture, grant);
  assert.equal(cut.stop, 0);
  assert.equal(cut.pc, fixture.symbols.get('end'));
  assert.equal(cut.units, BigInt(grant));
  assert.equal(cut.retired, cut.units);
  assert.equal(cut.entryRetired, cut.units - 4n);
  assert.equal(cut.tierRetired, 0n);
  assert.equal(cut.entries, 1n); // the exact live register cycle, not its setup
  assert.equal(cut.gpr[11], 0n);
  assert.equal(cut.gpr[12], BigInt(length * laps));
  assert.equal(cut.flags & 0x8d5n, 0x44n);
});

test('the same reached DEC/JNZ span does not depend on an unrelated initial NOP', async t => {
  const laps = 5000;
  const body = 60;
  const witness = await assemble([
    'nop', 'init:', 'xor %r8d,%r8d', `mov $${laps},%ecx`,
    'head:', `.rept ${body}`, 'add $1,%r8d', '.endr',
    'dec %ecx', 'jnz head', 'end:', 'push %r8', 'mov %rsp,%rsi', 'mov $8,%edx',
    'mov $1,%edi', 'mov $1,%eax', 'syscall', 'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ].join('\n'));
  const launch = await openDirect(module);
  const directory = await mkdtemp(join(tmpdir(), 'sods-direct-latch-'));
  try {
    for (const enterNop of [false, true]) {
      const bytes = Buffer.from(witness.bytes);
      const entry = witness.symbols.get(enterNop ? '_start' : 'init');
      assert(entry !== undefined);
      bytes.writeBigUInt64LE(entry, 24); // Only ELF e_entry changes, not the code or its addresses.
      const binary = join(directory, enterNop ? 'nop' : 'skip');
      await writeFile(binary, bytes, {mode: 0o700});
      const native = spawnSync(binary, [], {timeout: 3000});
      assert.ifError(native.error);
      assert.equal(native.status, 37);
      assert.equal(native.stdout.readBigUInt64LE(), BigInt(body * laps));
      const loopWork = BigInt(laps * (body + 2));
      const grant = Number(loopWork) + 2 + Number(enterNop);
      const cut = await observed(t, launch, {...witness, bytes, native}, grant);
      assert.equal(cut.stop, 0);
      assert.equal(cut.pc, witness.symbols.get('end'));
      assert.equal(cut.retired, BigInt(grant));
      assert.equal(cut.units, cut.retired);
      assert.equal(cut.entryRetired, loopWork);
      assert.equal(cut.entries, 1n);
      assert.equal(cut.tierRetired, 0n);
      assert.equal(cut.gpr[8], BigInt(laps * body));
      assert.equal(cut.gpr[1], 0n);
    }
  } finally {
    await rm(directory, {recursive: true, force: true});
  }
});

test('Direct keeps proven arithmetic and bitwise laps in one reached span', async t => {
  const cases = [
    ['translation', 'dec %r11d', ['add $3,%r12d', 'add $3,%r12d', 'sub $9,%r12d', 'cmp $2,%r12d']],
    ['doubling', 'dec %r11', ['add %r12,%r12', 'add %r12,%r12', 'sub $13,%r12', 'add $7,%r12']],
    ['reset', 'dec %r11d', ['sub %r12d,%r12d', 'sub %r12d,%r12d', 'add $49,%r12d', 'sub $65,%r12d']],
    ['masks', 'dec %r11', ['xor $35,%r12', 'xor $35,%r12', 'and $-3,%r12', 'or $16,%r12', 'xor $20,%r12']],
    ['read only', 'dec %r11d', ['cmp $7,%r12d', 'cmp $7,%r12d', 'test %r12d,%r12d']],
  ] as const;
  const launch = await openDirect(module);
  const laps = 39;
  for (const [name, dec, body] of cases) {
    const fixture = await assemble([
      'jmp init', '.balign 32', 'init:', `mov $${laps},%r11`,
      'movabs $0xfedcba9876543210,%r12', 'lea head(%rip),%r10',
      'head:', ...body, dec, 'jz end', 'jmp *%r10',
      'end:', 'pushfq', 'push %r11', 'push %r12',
      'mov %rsp,%rsi', 'mov $24,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
      'mov $37,%edi', 'mov $60,%eax', 'syscall',
    ].join('\n'));
    assert.equal(fixture.native.status, 37, name);
    assert.equal(fixture.native.stdout.length, 24, name);
    const cost = body.length + 3;
    const terminal = 4 + laps * cost - 1;
    for (const grant of [4 + cost, 4 + (laps - 2) * cost + 2, terminal]) {
      const cut = await observed(t, launch, fixture, grant);
      assert.equal(cut.stop, 0, name);
      assert.equal(cut.retired, BigInt(grant), name);
      assert.equal(cut.entryRetired, cut.retired - 4n, name);
      assert.equal(cut.entries, 1n, name);
      assert.equal(cut.tierRetired, 0n, name);
      if (grant === terminal) {
        assert.equal(cut.pc, fixture.symbols.get('end'), name);
        assert.equal(BigInt.asUintN(64, cut.gpr[12]), fixture.native.stdout.readBigUInt64LE(), name);
        assert.equal(cut.gpr[11], fixture.native.stdout.readBigUInt64LE(8), name);
        assert.equal(cut.flags & 0x8d5n, fixture.native.stdout.readBigUInt64LE(16) & 0x8d5n, name);
      }
    }
  }
});

test('Direct preserves Linux flags for mixed, self and partial-width arithmetic at every cut', async t => {
  for (const [reg, counter] of [['%r12d','%r11d'], ['%r12','%r11']]) {
    const sequence = [
      `add $-7,${reg}`, `add $-7,${reg}`, `sub $-2,${reg}`,
      `add ${reg},${reg}`, `add ${reg},${reg}`, `xor $37,${reg}`,
      `or $4,${reg}`, `and $-2,${reg}`, `cmp $-1,${reg}`,
    ];
    const fixture = await assemble([
      'jmp init', '.balign 32', 'init:', 'mov $3,%r11',
      'mov $-1,%r12', 'lea head(%rip),%r10', 'head:', ...sequence,
      `dec ${counter}`, 'jz end', 'jmp *%r10', 'end:',
      'pushfq', 'push %r12', 'mov %rsp,%rsi', 'mov $16,%edx', 'mov $1,%edi',
      'mov $1,%eax', 'syscall', 'mov $37,%edi', 'mov $60,%eax', 'syscall',
    ].join('\n'));
    assert.equal(fixture.native.status, 37);
    const launch = await openDirect(module);
    const terminal = 4 + 3 * (sequence.length + 3) - 1;
    for (let grant = 4; grant <= terminal; grant++) {
      const cut = await observed(t,launch, fixture, grant);
      assert.equal(cut.stop, 0);
      assert.equal(cut.retired, BigInt(grant));
      assert.equal(cut.units, cut.retired);
      assert.equal(cut.entryRetired, cut.retired - 4n);
    }
  }
});

test('portable roots cannot bind a different launch or outlive their owner', async () => {
  const fixture = await assemble([
    'xor %r12d,%r12d', 'mov $23,%ecx',
    'again: add $7,%r12', 'dec %ecx', 'jnz again',
    'cmp $161,%r12', writeAndExit,
  ].join('\n'), true);
  assert.equal(fixture.native.status, 37);

  function prepare(bias: bigint) {
    const e = new WebAssembly.Instance(module, {io:{write:() => assert.fail()}}).exports;
    const elf = fixture.bytes;
    assert.equal(wasmNumber(e,'sods_source_begin',BigInt(elf.length),bias,1), 1);
    for (let size; (size = wasmNumber(e,'sods_source_length') >>> 0);) {
      const at = Number(wasmWord(e,'sods_source_offset')), p = wasmNumber(e,'sods_source_pointer') >>> 0;
      assert.ok(p && at >= 0 && at + size <= elf.length);
      new Uint8Array(wasmMemory(e).buffer, p, size).set(elf.subarray(at, at + size));
      assert.notEqual(wasmNumber(e,'sods_source_commit'), 0);
    }
    const p = wasmNumber(e,'sods_input',4) >>> 0;
    new Uint8Array(wasmMemory(e).buffer, p, 4).fill(0);
    assert.equal(wasmNumber(e,'sods_prepare_direct_v1',bias,1), 1);
    assert.equal(wasmNumber(e,'sods_entry_packet',1), 0);
    assert.equal(wasmNumber(e,'sods_entry_bind',1), 0);
    assert.equal(wasmNumber(e,'sods_stage_entry'), 1);
    assert.equal(wasmNumber(e,'sods_entry_bind',1), 0);
  }
  const biases = [0x100400000n, 0x700400000n];
  for (const bias of biases) prepare(bias);

  const normal = await open(module), fixed = await openFixed(module), launch = await openDirect(module);
  const programs = biases.map(loadBias => normal(fixture.bytes,{loadBias}));
  for (const [i,id] of programs.entries()) {
    const owner = new WebAssembly.Instance(await id.module(), {io:{write:() => assert.fail()}}).exports;
    const slots = wasmTable(owner).length;
    const other=programs[1-i];
    assert(other);
    assert.throws(()=>other.connect(owner),/root origin/);
    assert.equal(wasmTable(owner).length, slots);
    assert.equal(wasmWord(owner,'sods_work',10), 0n);
    wasmVoid(owner,'sods_discard');
    assert.throws(() => id.connect(owner), /root origin/);
  }
  for (const loadBias of biases) {
    const args = {loadBias, argv:['guest'], env:[], randomBytes:new Uint8Array(16)};
    const image = normal(fixture.bytes, args), compact = fixed(fixture.bytes, args);
    assert.deepEqual(image.bytes, compact.bytes);
    for (const route of [image.bytes, compact, launch]) {
      const chunks: Buffer[] = [];
      const write = (fd: number, bytes: Uint8Array) => {
        assert.equal(fd, 1);
        chunks.push(Buffer.from(bytes));
        return bytes.length;
      };
      const status = await (typeof route === 'function' ? route(fixture.bytes,write,args) : run(route,write,args));
      assert.equal(status, fixture.native.status);
      assert.deepEqual(Buffer.concat(chunks), fixture.native.stdout);
    }
  }
});

test('reached carry runs cross pages and preserve Linux state before and after either backedge', async t => {
  const launch = await openDirect(module);
  const repeat = 1400;
  const argv = ['guest'];
  const write = [
    'pushfq', 'push %r11', 'push %r12',
    'mov %rsp,%rsi', 'mov $24,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
    'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ];
  const cases = [
    {name:'dword immediate ADC', op:'adc $7,%r12d', pad:0},
    {name:'qword stable register SBB', op:'sbb %r13,%r12', pad:1},
    {name:'qword self ADC', op:'adc %r12,%r12', pad:1},
    {name:'changing DEC32 input', op:'adc %r11,%r12', pad:1, ordered:['sbb $1,%r12']},
    {name:'mixed carry producers', op:'adc %r13,%r12', pad:1, ordered:['test %r12,%r12', 'sbb $3,%r12']},
  ] as const;

  for (const shape of cases) {
    const {name,op,pad} = shape;
    const ordered = 'ordered' in shape ? shape.ordered : [];
    const laps = ordered.length ? 6 : 41;
    // The Dword DEC clears the high half only after the first payload.
    const counter = 0x1234_5678_0000_0000n | BigInt(laps);
    const header = [
      'jmp init', '.balign 32', 'init:',
      'movabs $0x8ffeeddccbbaa987,%r12', 'movabs $0xfffffffdfedcba98,%r13',
      `movabs $0x${counter.toString(16)},%r11`, 'lea head(%rip),%r10', 'stc', 'jmp head',
      '.p2align 12', `.fill ${pad},1,0x90`, 'head:',
    ];
    const payload = (count: number) => [`.rept ${count}`, op, '.endr'];
    const setup = 7;
    const compare = (cut: Cut, oracle: Buffer, grant: number, pc: bigint | undefined) => {
      assert.equal(cut.stop, 0, name);
      assert.equal(cut.pc, pc, name);
      assert.equal(cut.units, BigInt(grant), name);
      assert.equal(cut.retired, cut.units, name);
      assert.equal(cut.entryRetired, cut.units - BigInt(setup), name);
      assert.equal(cut.entries, 1n, name);
      assert.equal(cut.tierRetired, 0n, name);
      assert.equal(BigInt.asUintN(64, cut.gpr[12]), oracle.readBigUInt64LE(), name);
      assert.equal(BigInt.asUintN(64, cut.gpr[11]), oracle.readBigUInt64LE(8), name);
      assert.equal(cut.flags & 0x8d5n, oracle.readBigUInt64LE(16) & 0x8d5n, name);
    };

    // Independent native prefixes take exactly the same instructions and
    // preserve the flags while reporting bytes. In particular, the first
    // oracle reads high bits of the countdown before its first DEC.
    const firstCut = repeat - 1;
    const prefix = await assemble([...header,...payload(firstCut),...write].join('\n'));
    const beforeBranch = await assemble([
      ...header,...payload(repeat),...ordered,'dec %r11d',...write,
    ].join('\n'));
    for (const f of [prefix,beforeBranch]) {
      assert.ifError(f.native.error);
      assert.equal(f.native.status,37,name);
      assert.equal(f.native.stdout.length,24,name);
    }

    for (const direct of [true,false]) {
      const backedge = direct ? ['jnz head'] : ['jz end','jmp *%r10'];
      const fixture = await assemble([
        ...header,...payload(repeat),'after_run:',...ordered,'dec %r11d','branch:',...backedge,'end:',...write,
      ].join('\n'));
      assert.ifError(fixture.native.error);
      assert.equal(fixture.native.status,37,name);
      const head=fixture.symbols.get('head'), after=fixture.symbols.get('after_run');
      assert(head !== undefined && after !== undefined);
      assert.notEqual(head >> 12n, (after - 1n) >> 12n, name);
      const stride=(after-head)/BigInt(repeat);
      const length=repeat+ordered.length;
      const term=setup+laps*(length+(direct?2:3))-Number(!direct);
      const cuts = [
        [setup+firstCut,prefix.native.stdout,head+BigInt(firstCut)*stride],
        [setup+length+1,beforeBranch.native.stdout,fixture.symbols.get('branch')],
        [term,fixture.native.stdout,fixture.symbols.get('end')],
      ] as const;
      for (const [grant,oracle,pc] of cuts) {
        compare(await observed(t,launch,fixture,grant),oracle,grant,pc);
      }
      // Public Direct without metering must deliver the same owned output.
      const chunks: Buffer[]=[];
      assert.equal(await launch(fixture.bytes,(fd,b)=>{
        assert.equal(fd,1);chunks.push(Buffer.from(b));return b.length;
      },{argv,env:[],randomBytes:new Uint8Array(16)}),37,name);
      assert.deepEqual(Buffer.concat(chunks),fixture.native.stdout,name);
    }
  }
});
