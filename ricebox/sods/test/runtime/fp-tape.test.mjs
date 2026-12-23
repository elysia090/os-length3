import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import {assemble, guest, translator} from './native-oracle.mjs';
import {bootDirect} from './branch-dag/direct-owner.mjs';
import {instantiate} from '../../src/engine.mjs';
import {openDirect} from '../../src/index.mjs';
import {instructions} from './register-loop/shape.mjs';

const module = await WebAssembly.compile(translator);
const out = () => assert.fail('unexpected output');
async function grant(process,budget) {
  let left=budget;
  const initial=process.work().units;
  for(let i=0;i<16;i++){
    const stop=process.run(left,true);
    if(stop.code!==6)return stop;
    assert.ok(await process.compilePending());
    const used=process.work().units-initial;
    assert.ok(used<=BigInt(budget));
    left=budget-Number(used);
  }
  assert.fail('repeated compile');
}
function prepare(f, write=out) {
  const direct=bootDirect(module,f.elf,write,true);
  direct.enableEntry();
  direct.linkedEntries();
  const raw=instantiate(module,out,{});
  raw.load(f.elf,{argv:['guest'],env:[],random:new Uint8Array(16)});
  return [direct,raw];
}

const init = ['movdqu seed(%rip),%xmm0','movsd factor(%rip),%xmm1',
              'movsd delta(%rip),%xmm2','movdqu initial(%rip),%xmm4',
              'movdqu increments(%rip),%xmm5','mov $131072,%ecx'];
const payload = ['mulsd %xmm1,%xmm0','addsd %xmm2,%xmm0','pshufd $0x39,%xmm4,%xmm4','paddd %xmm5,%xmm4'];
const write = ['lea -48(%rsp),%rsp','movdqu %xmm0,(%rsp)','movdqu %xmm4,16(%rsp)',
               'stmxcsr 32(%rsp)','movl $0,36(%rsp)','pushfq','pop %rax','movq %rax,40(%rsp)',
               'mov %rsp,%rsi','mov $1,%edi','mov $48,%edx','mov $1,%eax','syscall',
               'mov $37,%edi','mov $60,%eax','syscall'];
const data = ['.p2align 4','seed: .double 0.1','.quad 0x8a77c2eab3501def','factor: .quad 0x3ff0000000400000',
              'delta: .double 0.2','initial: .long 0xfffff19a,0x20c4007f,0x401190e9,0xff03ff00',
              'increments: .long 0x91f0da11,0x1013301f,0x04300a11,0x0aff085c'];
const fixture = assemble(guest([...init,'loop:',...payload,'dec %ecx','jnz loop',...write].join('\n'),data.join('\n')));

test('one mixed register plan matches raw at every budget phase and Linux at output', async () => {
  const output=[];
  const [direct,raw]=prepare(fixture,(fd,b)=>{
    assert.equal(fd,1); output.push(Buffer.from(b)); return b.length;
  });
  for (const budget of [0,1,1,3,2,1,1,1,1,1,1,1,3,5,6,7,12,123,4512,783,60803]) {
    assert.deepEqual(await grant(direct,budget),raw.run(budget));
    assert.deepEqual(direct.context(),raw.context());
    assert.equal(direct.work().retired,raw.work().retired);
  }
  assert.ok(direct.work().compiledRetired>50000n);
  const linux=spawnSync(fixture.file,[],{env:{}});
  assert.ifError(linux.error); assert.equal(linux.status,37);
  for (let i=0;i<8 && !output.length;i++) await grant(direct,1000000);
  assert.deepEqual(Buffer.concat(output),linux.stdout);
  const end=await grant(direct,1000000);
  assert.equal(end.exit,37);
  assert.equal(direct.work().retired,786454n);
});

test('the first subnormal result stops at the precise mixed operation without undoing its predecessor', async () => {
  const trap = assemble(guest(
    [...init,'loop:','paddd %xmm5,%xmm4',
     'mulsd %xmm1,%xmm0','addsd %xmm2,%xmm0','dec %ecx','jnz loop',
     'mov $37,%edi','mov $60,%eax','syscall'].join('\n'),
    data.join('\n').replace('seed: .double 0.1','seed: .quad 0x0030000000000000')
      .replace('0x3ff0000000400000','0x3fe0000000000000')
      .replace('delta: .double 0.2','delta: .double 0')));
  const [direct,raw]=prepare(trap);
  const ended=await grant(direct,1000000), reference=raw.run(1000000);
  assert.equal(reference.code,3);
  assert.deepEqual(ended,reference);
  assert.deepEqual(direct.context(),raw.context());
  assert.equal(direct.work().retired,raw.work().retired);
  assert.equal(direct.work().retired,17n);
  // One taken lap offered a region; the next PADD committed before
  // the subnormal MUL refused the very next instruction.
  assert.equal(direct.work().compiledRetired,6n);
});

test('an aligned generated lap publishes DEC flags at both signed widths', async () => {
  for (const qword of [false,true]) {
    const reg=qword ? '%rcx' : '%ecx';
    const start=qword ? '0x8000000000000002' : '0x97ba123480000002';
    const testCode=[
      ...init.slice(0,-1), 'xor %eax,%eax', 'cmp $1,%eax',
      'movabs $'+start+',%rcx', 'loop:', ...payload, 'dec '+reg,'jnz loop',...write,
    ];
    const image=assemble(guest(testCode.join('\n'),data.join('\n')));
    const [direct,raw]=prepare(image);
    for (const budget of [8,6,6,6,6,7,5]) {
      assert.deepEqual(await grant(direct,budget),raw.run(budget));
      assert.deepEqual(direct.context(),raw.context());
      assert.equal(direct.work().retired,raw.work().retired);
      const c=direct.context();
      assert.equal(c.rflags & 1n,1n);
      if (c.gpr[1]===(qword?0x7fffffffffffffffn:0x7fffffffn)) {
        assert.equal(c.rflags & 0x800n,0x800n);
      }
    }
    assert.ok(direct.work().compiledRetired>0n);
  }
});

test('only observed starts count towards a local loop, not the extent of unused BSS', async () => {
  // With the first load at 0x400000, the first two images end exactly
  // at 64 KiB and one byte past it. The third has a sparse 6 MiB gap.
  for (const ops of [['addsd %xmm2,%xmm0'], payload]) {
    const lap = ops.length + 2;
    const text = guest([...init, 'loop:', ...ops, 'dec %ecx', 'jnz loop', ...write].join('\n'), data.join('\n'));
    for (const [address, size] of [['0x40f000', 4096], ['0x40f000', 4097], ['0xa00000', 4096]]) {
      const image = assemble(text + `.bss\n.skip ${size}\n`,
        `SECTIONS { .bss ${address} (NOLOAD) : { *(.bss) } } INSERT AFTER .data;`);
      const output = [];
      const [direct, raw] = prepare(image, (fd, bytes) => {
        assert.equal(fd, 1);
        output.push(Buffer.from(bytes));
        return bytes.length;
      });
      // Observe one taken lap, split the next at every operation, then
      // consume all remaining laps up to the natural untaken edge.
      for (const grantSize of [init.length + lap, ...Array(lap).fill(1)]) {
        assert.deepEqual(await grant(direct, grantSize), raw.run(grantSize));
        assert.deepEqual(direct.context(), raw.context());
      }
      assert.equal((await grant(direct, (131072 - 2) * lap)).code, 0);
      assert.equal(direct.work().compiledRetired, BigInt((131072 - 1) * lap));
      assert.equal(direct.context().gpr[1], 0n);
      const native = spawnSync(image.file, [], {env: {}});
      assert.ifError(native.error);
      assert.equal(native.status, 37);
      for (let i = 0; i < 8 && !output.length; i++) await grant(direct, 100);
      assert.deepEqual(Buffer.concat(output), native.stdout);
      assert.equal((await grant(direct, 100)).exit, 37);
    }
  }
});

test('a paid interior cut rejoins the generated floating laps without an exact-helper call', async t => {
  const before = ['movdqu seed(%rip),%xmm0', 'movsd epsilon(%rip),%xmm1',
                  'addsd %xmm1,%xmm0', 'movdqu pair(%rip),%xmm4', 'mov $32768,%ecx'];
  const body = ['pshufd $0xe4,%xmm4,%xmm4', 'addsd %xmm4,%xmm0', 'dec %ecx', 'jnz loop'];
  const image = assemble(guest([...before,'loop:',...body,...write].join('\n'),[
    'seed: .double 2000000', '.quad 0x7711da002edfa731',
    'epsilon: .double 1.0e-24', 'pair: .double -2.0', '.quad 0x93fac832101b36c8',
  ].join('\n')));
  const Instance = WebAssembly.Instance;
  let helpers = 0;
  t.mock.method(WebAssembly, 'Instance', function (module, imports) {
    const original = imports?.engine?.stack;
    if (original) {
      const engine = {...imports.engine, stack(...args) {
        helpers++;
        return original(...args);
      }};
      return new Instance(module, {...imports,engine});
    }
    return new Instance(module,imports);
  });
  try {
    const linux=spawnSync(image.file,[],{env:{}});
    assert.ifError(linux.error);
    assert.equal(linux.status,37);
    for (let ordinal=0;ordinal<body.length;ordinal++) {
      const chunks=[];
      const [direct,raw]=prepare(image,(fd,bytes)=>{
        assert.equal(fd,1);
        chunks.push(Buffer.from(bytes));
        return bytes.length;
      });
      const opening=before.length+body.length;
      assert.deepEqual(await grant(direct,opening),raw.run(opening));
      assert.deepEqual(direct.context(),raw.context());
      for (let tail=0;tail<body.length;tail++) {
        // Exact input and output ordinal of this grant, not a host scheduling
        // budget or a synthetic check replacing the real compiled module.
        const cut = (ordinal+tail) % body.length;
        if (cut) assert.deepEqual(await grant(direct,cut),raw.run(cut));
        const paid=4096*body.length-cut;
        assert.deepEqual(await grant(direct,paid),raw.run(paid));
        assert.deepEqual(direct.context(),raw.context());
        assert.equal(helpers,0);
      }
      const remaining=(32768-1-4*4096)*body.length;
      const n=direct.work().compiledRetired;
      assert.deepEqual(await grant(direct,remaining),raw.run(remaining));
      assert.deepEqual(direct.context(),raw.context());
      assert.equal(direct.work().compiledRetired-n,BigInt(remaining));
      assert.equal(helpers,0);
      assert.equal((await grant(direct,64)).code,0); // actual write boundary
      assert.deepEqual(chunks,[linux.stdout]);
      assert.equal((await grant(direct,64)).exit,37);
    }
  } finally {
    t.mock.restoreAll();
  }
});

const integerData = [
  'starting: .double 2147483648',
  '.quad 0xaf3344f1854ec316',
  'high_lane: .quad 0xfff505f92c3164aa, 0x16283a9c213a18a2',
  'tiny: .double 1.0e-24',
].join('\n');
const integerReport = [
  'pushfq', 'pop %r12', 'sub $48,%rsp', 'movdqu %xmm0,(%rsp)',
  'movdqu %xmm15,16(%rsp)', 'mov %r12,32(%rsp)', 'stmxcsr 40(%rsp)',
  'mov %ecx,44(%rsp)', 'mov %rsp,%rsi', 'mov $48,%edx',
  'mov $1,%edi', 'mov $1,%eax', 'syscall', 'mov $37,%edi', 'mov $60,%eax', 'syscall',
];
function signedConversionSetup(count, invariant, sticky) {
  return [
    'movdqu starting(%rip),%xmm0', 'movdqu high_lane(%rip),%xmm15',
    ...(sticky ? ['movsd tiny(%rip),%xmm1', 'addsd %xmm1,%xmm0'] : []),
    'movabs $'+count+',%rcx', 'mov $'+invariant+',%r9d', 'stc',
  ];
}
function signedConversionLap(input = '%ecx', counter = '%ecx', bop = 'addsd', narrow = true) {
  return ['cvtsi2sd'+(narrow ? 'l ' : 'q ')+input+',%xmm15',
    bop+' %xmm15,%xmm0', 'dec '+counter, 'jnz loop'];
}
function fpFixture(steps) {
  return assemble(guest(steps.join('\n'), integerData));
}
function linuxOutput(image) {
  const native = spawnSync(image.file, [], {env:{}, timeout:4000});
  assert.ifError(native.error);
  assert.equal(native.status,37);
  return native.stdout;
}

test('ordinary Direct keeps signed dword conversion and its FP consumer on one lap', async t => {
  const laps = 32768;
  const launch = await openDirect(translator);
  const Instance = WebAssembly.Instance;
  let owner;
  t.mock.method(WebAssembly, 'Instance', function (...args) {
    const result = new Instance(...args);
    if (result.exports.sods_run_snapshot) owner = result.exports;
    return result;
  });
  try {
    for (const [src, counter, invariant, sticky, narrow] of [
      ['%ecx','%ecx',0,true,true],
      ['%ecx','%rcx',0,false,true],
      ['%r9d','%ecx',-2147483648,true,true], // exact cancellation to zero on the first lap
      ['%r9d','%rcx',-17,false,true],
      ['%r9d','%rcx',0,true,true], // zero conversion leaves XMM high lane and status unchanged
      ['%r9','%ecx',-17,true,false], // not the signed-dword proof
    ]) {
      owner = undefined;
      const setup = signedConversionSetup(laps, invariant, sticky);
      const lap = signedConversionLap(src,counter,'addsd',narrow);
      const image = fpFixture([...setup,'loop:',...lap,...integerReport]);
      const parts = [];
      const status = await launch(image.elf, (fd, bytes) => {
        assert.equal(fd,1);
        parts.push(Buffer.from(bytes));
        return bytes.length;
      }, {argv:['guest'], env:[], randomBytes:new Uint8Array(16)});
      assert.equal(status,37);
      assert.deepEqual(parts, [linuxOutput(image)]);
      const units = BigInt(setup.length+lap.length*laps+integerReport.length);
      assert.equal(owner.sods_work(0),units);
      assert.equal(owner.sods_work(10),units);
      assert.equal(owner.sods_work(9),narrow ? BigInt(lap.length*(laps-1)) : 0n);
    }
  } finally {
    t.mock.restoreAll();
  }
});

function fpState(c) {
  const result = Buffer.alloc(48);
  for (const [i, v] of [c.xmm[0],c.xmm[1],c.xmm[30],c.xmm[31],c.rflags].entries()) {
    result.writeBigUInt64LE(v,i*8);
  }
  result.writeUInt32LE(c.mxcsr,40);
  result.writeUInt32LE(Number(c.gpr[1]&0xffffffffn),44);
  return result;
}

test('every signed conversion cut preserves exact live state around signed and width boundaries', async () => {
  for (const [count, counter] of [
    ['0x97ba123480000002','%ecx'], // INT_MIN two completed laps later
    ['0x100000002','%rcx'],        // low dword goes through 0 and then -1
    ['0x8000000000000002','%rcx'], // signed overflow in the DEC, not in conversion
  ]) {
    const setup = signedConversionSetup(count, 0, true);
    const lap = signedConversionLap('%ecx',counter);
    const [direct, raw] = prepare(fpFixture([...setup,'loop:',...lap,...integerReport]));
    assert.deepEqual(await grant(direct,setup.length+lap.length),raw.run(setup.length+lap.length));
    for (let retired=1;retired<=3*lap.length;retired++) {
      assert.deepEqual(await grant(direct,1),raw.run(1));
      assert.deepEqual(direct.context(),raw.context());
      assert.equal(direct.work().retired,raw.work().retired);
      assert.equal(direct.work().compiledRetired,BigInt(retired));
      // The validated prefixes are taken on this input. JNZ has no
      // architectural effect other than PC and is absent in snapshots.
      const complete = Math.floor(retired/lap.length)+1;
      const tail = retired%lap.length;
      const cut = [...setup, ...Array.from({length:complete},()=>lap.slice(0,3)).flat(),
                   ...lap.slice(0,tail), ...integerReport];
      assert.deepEqual(fpState(direct.context()),linuxOutput(fpFixture(cut)));
    }
  }
});

test('a numeric refusal after exact conversion preserves the precise unsupported-instruction PC and prior work', async () => {
  const setup = signedConversionSetup('0x100000002',0,true);
  const lap = signedConversionLap('%ecx','%rcx','divsd');
  const [direct,raw] = prepare(fpFixture([...setup,'loop:',...lap,...integerReport]));
  const begun = await grant(direct,4096);
  const reference = raw.run(4096);
  assert.equal(reference.code,3);
  assert.deepEqual(begun,reference);
  assert.deepEqual(direct.context(),raw.context());
  const before = fpFixture([...setup, ...lap.slice(0,3), ...lap.slice(0,3),lap[0],...integerReport]);
  assert.deepEqual(fpState(direct.context()),linuxOutput(before));
  assert.equal(direct.work().retired,BigInt(setup.length+2*lap.length+1));
  assert.equal(direct.work().compiledRetired,BigInt(lap.length+1));
});

test('integral proofs admit a clear precision bit only for every exact prefix', async t => {
  const laps=32768;
  const launch=await openDirect(translator);
  const Instance=WebAssembly.Instance;
  let precise=0;
  t.mock.method(WebAssembly,'Instance',function(module,imports){
    const original=imports?.engine?.stack;
    if(original) {
      return new Instance(module,{...imports,engine:{...imports.engine,stack(...args){
        precise++;
        return original(...args);
      }}});
    }
    return new Instance(module,imports);
  });
  try {
    for (const [seed,addend,op,exact,low] of [
      ['-0.0',0,'addsd',true,0n],
      ['-0.0',0,'subsd',true,1n<<63n],
      ['4294967296',-2147483648,'addsd',true,null], // cancellation inside a compiled lap
      ['9007199254740991',1,'addsd',false,null], // the second lap really rounds
      ['1.5',1,'addsd',false,null], // exact arithmetic, but not on the integral proof grid
    ]) {
      const setup=signedConversionSetup(laps,addend,false);
      const lap=signedConversionLap('%r9d','%ecx',op);
      const image=assemble(guest([...setup,'loop:',...lap,...integerReport].join('\n'),
        integerData.replace('2147483648',seed)));
      const native=linuxOutput(image);
      const output=[];
      precise=0;
      assert.equal(await launch(image.elf,(fd,bytes)=>{
        assert.equal(fd,1);
        output.push(Buffer.from(bytes));
        return bytes.length;
      },{argv:['guest'],env:[],randomBytes:new Uint8Array(16)}),37);
      assert.deepEqual(output,[native]);
      assert.equal(precise===0,exact);
      if (low!==null) assert.equal(native.readBigUInt64LE(),low);
      assert.equal(native.readUInt32LE(40),seed==='9007199254740991'?0x1fa0:0x1f80);
    }

    const setup=signedConversionSetup('0x100000002',0,false);
    const lap=signedConversionLap('%ecx','%rcx');
    const [direct,raw]=prepare(fpFixture([...setup,'loop:',...lap,...integerReport]));
    const initial=setup.length+lap.length;
    assert.deepEqual(await grant(direct,initial),raw.run(initial));
    precise=0;
    for (const budget of [1,2,1,1,26,197,1,4096,7]) {
      assert.deepEqual(await grant(direct,budget),raw.run(budget));
      assert.deepEqual(direct.context(),raw.context());
      assert.equal(direct.context().mxcsr,0x1f80);
    }
    assert.equal(precise,0);
  } finally {
    t.mock.restoreAll();
  }
});

test('exact FP batching still yields the actual owner task turn between two writes', async () => {
  const setup=signedConversionSetup(32768,1,false);
  const lap=signedConversionLap('%ecx');
  const greeting=[
    'mov $1,%eax','mov $2,%edi','lea second(%rip),%rsi','mov $2,%edx','syscall',
    'mov $37,%edi','mov $60,%eax','syscall',
  ];
  const image=assemble(guest([...setup,'loop:',...lap,...integerReport.slice(0,-3),...greeting].join('\n'),
      integerData+'\nsecond: .ascii "OK"'));
  const linux=spawnSync(image.file,[],{env:{}});
  assert.ifError(linux.error);
  assert.equal(linux.status,37);
  assert.equal(linux.signal,null);
  const launch=await openDirect(translator);
  const channel=new MessageChannel();
  const order=[], output=[];
  channel.port1.onmessage=({data})=>order.push(data);
  try {
    const status=await launch(image.elf,(fd,bytes)=>{
      order.push(fd);
      if (fd===1) channel.port2.postMessage('owner turn');
      output.push(Buffer.from(bytes));
      return bytes.length;
    },{argv:['guest'],env:[],randomBytes:new Uint8Array(16)});
    assert.equal(status,37);
    assert.deepEqual(order,[1,'owner turn',2]);
    assert.deepEqual(output,[linux.stdout,linux.stderr]);
    assert.equal(output[0].readUInt32LE(40),0x1f80);
  } finally {
    channel.port1.close();
    channel.port2.close();
  }
});

test('pure dependent FP steps use low f64 locals through whole laps and exact cuts', async t => {
  const setup=[
    'movdqu start(%rip),%xmm0','movsd factor(%rip),%xmm1','movsd delta(%rip),%xmm2',
    'movsd epsilon(%rip),%xmm3','addsd %xmm3,%xmm0','mov $32768,%ecx','stc',
  ];
  const lap=['mulsd %xmm1,%xmm0','addsd %xmm2,%xmm0','dec %ecx','jnz loop'];
  const image=assemble(guest([...setup,'loop:',...lap,...integerReport].join('\n'),[
    'start: .double 1.0','.quad 0x74e154d5a1b7093f','factor: .quad 0x3ff0000000400000',
    'delta: .double 0.125','epsilon: .double 1.0e-24',
  ].join('\n')));
  const native=linuxOutput(image);
  const {Instance,compile}=WebAssembly, peers=[];
  let precise=0;
  t.mock.method(WebAssembly,'Instance',function(module,imports) {
    const original=imports?.engine?.stack;
    if(!original)return new Instance(module,imports);
    return new Instance(module,{...imports,engine:{...imports.engine,stack(...args) {
      precise++;
      return original(...args);
    }}});
  });
  t.mock.method(WebAssembly,'compile',async function(bytes) {
    const m=await Reflect.apply(compile,WebAssembly,[bytes]);
    if (WebAssembly.Module.imports(m).some(i=>i.module==='engine' && i.name==='stack')) {
      peers.push(instructions(new Uint8Array(bytes)));
    }
    return m;
  });
  try {
    const chunks=[];
    const [direct,raw]=prepare(image,(fd,bytes)=>{
      assert.equal(fd,1);
      chunks.push(Buffer.from(bytes));
      return bytes.length;
    });
    const initial=setup.length+lap.length;
    assert.deepEqual(await grant(direct,initial),raw.run(initial));
    let paid=0;
    for(const budget of [1,512,1,256,1,8192]) {
      paid+=budget;
      assert.deepEqual(await grant(direct,budget),raw.run(budget));
      assert.deepEqual(direct.context(),raw.context());
    }
    const rest=(32768-1)*lap.length-paid;
    assert.deepEqual(await grant(direct,rest),raw.run(rest));
    assert.deepEqual(direct.context(),raw.context());
    assert.equal(precise,0);
    assert.equal(direct.work().compiledRetired,BigInt((32768-1)*lap.length));
    assert.equal(direct.context().xmm[1],0x74e154d5a1b7093fn);
    assert.equal(peers.length,1);
    assert.deepEqual(peers[0].tables,[4]);
    for (const opcode of [0x2b,0x39,0xa0,0xa2]) {
      assert.ok(peers[0].operations.some(i=>i.op===opcode));
    }
    assert.equal((await grant(direct,64)).code,0);
    assert.deepEqual(chunks,[native]);
    assert.equal((await grant(direct,64)).exit,37);
  } finally {
    t.mock.restoreAll();
  }
});

test('a pure FP boundary preserves the last MUL and refuses the exact ADD PC', async () => {
  const setup=[
    'movdqu start(%rip),%xmm0','movsd factor(%rip),%xmm1','movsd delta(%rip),%xmm2',
    'movsd prime(%rip),%xmm3','movsd tiny(%rip),%xmm4','addsd %xmm4,%xmm3',
    'mov $32768,%ecx','stc',
  ];
  const lap=['mulsd %xmm1,%xmm0','addsd %xmm2,%xmm0','dec %ecx','jnz loop'];
  const data=[
    'start: .quad 0x0050000000000000','.quad 0xa7cbf48e0d630a29',
    'factor: .double 0.5','delta: .quad 0x8010000000000000',
    'prime: .double 1.0','tiny: .double 1.0e-24',
  ].join('\n');
  const fixture=assemble(guest([...setup,'loop:',...lap,...integerReport].join('\n'),data));
  const [direct,raw]=prepare(fixture);
  const actual=await grant(direct,4096);
  const reference=raw.run(4096);
  assert.equal(reference.code,3); // this profile leaves subnormal arithmetic uncommitted
  assert.deepEqual(actual,reference);
  assert.deepEqual(direct.context(),raw.context());
  assert.equal(direct.work().retired,BigInt(setup.length+2*lap.length+1));
  assert.equal(direct.work().compiledRetired,5n);
  const full=lap.slice(0,3); // JNZ changes only PC; report the same real numeric prefix.
  const prefix=assemble(guest([...setup,...full,...full,lap[0],...integerReport].join('\n'),data));
  assert.deepEqual(fpState(direct.context()),linuxOutput(prefix));
});
