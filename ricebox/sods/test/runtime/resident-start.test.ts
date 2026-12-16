import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import type {Engine} from '../../src/sdk/engine.ts';
import type {OutputSink} from '../../src/sdk/contracts.ts';
import {openDirect} from '../../src/sdk/index.ts';
import {instantiate} from '../../src/sdk/engine.ts';
import {assemble, guest, translator} from './native-oracle.ts';
import {bootDirect} from './branch-dag/direct-owner.ts';
import {captureDirect, isDirect, mockInstance, wasmMemory, wasmNumber, wasmWord} from './startup-observation.ts';

type Write = readonly [fd: number, bytes: Buffer];
function receive(output: Write[]): OutputSink {
  return (fd,bytes)=>{
    output.push([fd,Buffer.from(bytes)]);
    return bytes.length;
  };
}

type GraphReceipt = {starts: bigint; graph: bigint; retired: bigint};

const module=await WebAssembly.compile(translator);
const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
const demo = assemble(guest(`
  movabs $0x1020304050607080,%rax
  mov $255,%ah
  addw $1,%ax
  mov %ax,%cx
  cmpw $0xff81,%cx
  leal text(%rip),%esi
  mov $1,%eax
  mov $1,%edi
  mov $6,%edx
  .byte 0x48,0x0f,5
  mov $37,%edi
  mov $60,%eax
  syscall
text: .ascii "hello!"`));

test('register-only entry shares real syscall effects, including an output cut', async t => {
  const linux = spawnSync(demo.file, [], {env:{}});
  assert.equal(linux.status, 37);
  const {peers:linked}=captureDirect(t);
  const direct = await openDirect(module);
  const actual: Buffer[] = [];
  assert.equal(await direct(demo.elf, (fd: number, bytes: Uint8Array) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), 37);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.deepEqual(linked, []);
});

test('finite grants publish the same complete CPU state at every cut', () => {
  const output: Write[] = [], reference: Write[] = [];
  const direct=bootDirect(module,demo.elf,receive(output));
  direct.enableEntry();
  const raw=instantiate(module,receive(reference),{});
  raw.load(demo.elf, {argv:['guest'], env:[], random:new Uint8Array(16)});
  assert.equal(direct.entryWork().starts, 10n);
  assert.equal(direct.entryWork().emitted, 0n);
  for (const budget of [0, 1, 1, 0, 2, 2, 3, 1, 0, 1, 2]) {
    assert.deepEqual(direct.run(budget), raw.run(budget));
    assert.deepEqual(direct.context(), raw.context());
    assert.equal(direct.work().retired, raw.work().retired);
    assert.equal(direct.work().units, raw.work().units);
  }
  assert.deepEqual(output, reference);
  // The two post-syscall moves enter only after the real syscall commits.
  assert.equal(direct.entryWork().retired, 11n);
});

test('a changed executable byte invalidates the resident proof at a cut', t => {
  const {owner:root}=captureDirect(t);
  const fixture = assemble(guest('nop; mov $37,%edi; mov $60,%eax; syscall'));
  const direct = bootDirect(module, fixture.elf, () => assert.fail('unexpected output'));
  direct.enableEntry();
  assert.equal(direct.run(1).code, 0);
  assert.equal(direct.entryWork().retired, 1n);
  const pc = direct.context().pc;
  const ptr = wasmNumber(root(),'sods_program_address',pc,5n,1);
  assert.notEqual(ptr, -1);
  new Uint8Array(wasmMemory(root()).buffer, ptr >>> 0, 5)[1] = 81;
  assert.equal(direct.run(3).exit, 81);
  assert.equal(direct.entryWork().retired, 1n);
});

test('the full repeated record is reused but RIP and budget cuts belong to each real start', () => {
  const fixture = assemble(guest(
    '.byte 0x48,0x8d,0x05,0,0,0,0; .byte 0x48,0x8d,0x05,0,0,0,0\n'
    +'add $1,%al; add $2,%al; mov $37,%edi; mov $60,%eax; syscall'
  ));
  const direct = bootDirect(module, fixture.elf, () => assert.fail('unexpected output'));
  direct.enableEntry();
  const raw = instantiate(module, () => assert.fail('unexpected output'), {});
  raw.load(fixture.elf, {argv:['guest'], env:[], random:new Uint8Array(16)});
  const initial = direct.context().pc;
  assert.equal(direct.entryWork().starts, 7n);
  assert.equal(direct.entryWork().fetched, 30n);
  assert.equal(direct.entryWork().decoded, 6n);
  for (const expected of [initial + 7n, initial + 14n]) {
    assert.deepEqual(direct.run(1), raw.run(1));
    assert.deepEqual(direct.context(), raw.context());
    assert.equal(direct.context().gpr[0], expected);
  }
  for (const budget of [0, 1, 2, 2]) {
    assert.deepEqual(direct.run(budget), raw.run(budget));
    assert.deepEqual(direct.context(), raw.context());
    assert.equal(direct.work().units, raw.work().units);
    assert.equal(direct.work().retired, raw.work().retired);
  }
  assert.equal(direct.entryWork().retired, 6n);
});

test('a logical entry spanning two pages is not certified as one page', async t => {
  const fixture = assemble('.global _start\n.text\n.p2align 12\n.fill 4094,1,0x90\n'
    +'_start: lea text(%rip),%rsi; mov $1,%eax; mov $1,%edi; mov $1,%edx; syscall\n'
    +'mov $37,%edi; mov $60,%eax; syscall\ntext: .ascii "X"\n');
  const linux = spawnSync(fixture.file, [], {env:{}});
  assert.equal(linux.status, 37);
  const {peers:linked}=captureDirect(t);
  const direct = await openDirect(module), actual: Buffer[] = [];
  assert.equal(await direct(fixture.elf, (fd: number, bytes: Uint8Array) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), 37);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.equal(linked.length, 0, 'a cross-page entry still uses the ordinary owner');
});

test('Direct decodes either actually reached overlapping instruction start', async t => {
  const fixture = assemble(guest(
    'mov $0,%ebx; add $1,%ebx; mov (%rsp),%edi; cmp $1,%edi; jne inner\n'
    +'whole: .byte 0xb8\ninner: .byte 0xb8,37,0,0,0x90\n'
    +'mov %eax,%edi; and $255,%edi; mov $60,%eax; syscall'
  ));
  const {owner}=captureDirect(t);
  const direct = await openDirect(module);
  for (const extras of [[], ['extra']]) {
    const linux = spawnSync(fixture.file, extras, {env:{}});
    assert.equal(linux.status, extras.length ? 37 : 184);
    assert.equal(await direct(fixture.elf, () => assert.fail('unexpected output'),
       {...options, argv: ['guest', ...extras]}), linux.status);
    assert.equal(wasmWord(owner(),'sods_work',20), 0n);
    assert.equal(wasmWord(owner(),'sods_work',0), extras.length ? 10n : 11n);
    assert.equal(wasmWord(owner(),'sods_work',10), wasmWord(owner(),'sods_work',0));
  }
});

test('Direct refuses a compiler without the current entry before feeding input', async t => {
  mockInstance(t,(_module,_imports,instantiate)=>{
    const result=instantiate();
    if (!isDirect(result.exports)) return result;
    return {exports:{...result.exports, sods_prepare_direct_v1:undefined,
      sods_source_begin(){assert.fail('an incompatible compiler must not receive the ELF');}}};
  });
  const direct = await openDirect(module);
  await assert.rejects(direct(demo.elf, () => assert.fail('unexpected output'), options),
    {name:'TypeError', message:'incompatible Sods direct entry compiler'});
});

test('sequence runs preserve dependent carry, same-op widths and middle-grant register state', () => {
  const fixture = assemble(guest(
    'mov $0xfe,%eax; cmp $0xff,%al\n'
    +'.rept 387\nadc $1,%al\n.endr\n'
    +'.rept 17\nmov %ah,%al\n.endr\n'
    +'.rept 5\nlea 0(%rip),%rdi\n.endr\n'
    +'mov $37,%edi; mov $60,%eax; syscall'
  ));
  const direct = bootDirect(module, fixture.elf, () => assert.fail('unexpected output'));
  direct.enableEntry();
  const raw = instantiate(module, () => assert.fail('unexpected output'), {});
  raw.load(fixture.elf, {argv:['guest'], env:[], random:new Uint8Array(16)});
  assert.equal(direct.entryWork().starts, 414n);
  assert.equal(direct.entryWork().decoded, 8n);
  for (const budget of [0, 1, 1, 1, 127, 127, 90, 40, 2, 8, 8, 3, 2, 3]) {
    assert.deepEqual(direct.run(budget), raw.run(budget));
    assert.deepEqual(direct.context(), raw.context());
    assert.equal(direct.work().units, raw.work().units);
    assert.equal(direct.work().retired, raw.work().retired);
  }
  assert.equal(direct.entryWork().retired, 413n);
});


test('post-syscall RIP-relative repetitions use the chosen real PC at every grant cut', () => {
  const fixture = assemble(guest(
    'mov $39,%eax; syscall\n'
    +'.rept 17\nlea 0(%rip),%r8\n.endr\n'
    +'series_end: lea series_end-37(%rip),%r9\n'
    +'sub %r9,%r8; mov %r8d,%edi; mov $60,%eax; syscall'
  ));
  assert.equal(spawnSync(fixture.file, [], {env:{}}).status, 37);
  const noOutput = () => assert.fail('unexpected output');
  const direct = bootDirect(module, fixture.elf, noOutput);
  direct.enableEntry();
  const raw = instantiate(module, noOutput, {});
  raw.load(fixture.elf, {argv:['guest'], env:[], random:new Uint8Array(16)});
  assert.equal(direct.entryWork().starts, 2n);
  let stop: ReturnType<Engine['run']> | undefined;
  for (const budget of [0, 2, 1, 8, 7, 1, 2, 1, 1, 1]) {
    stop = direct.run(budget);
    assert.deepEqual(stop, raw.run(budget));
    assert.deepEqual(direct.context(), raw.context());
    const work = direct.work();
    assert.equal(work.retired, raw.work().retired);
    if (work.retired >= 3n && work.retired <= 19n) {
      assert.equal(direct.context().gpr[8], direct.context().pc);
    }
  }
  assert(stop);
  assert.equal(stop.exit, 37);
  assert.equal(direct.entryWork().retired, 22n);
});

test('mutation at a post-syscall run cut consumes only the newly authorized bytes', t => {
  const {owner}=captureDirect(t);
  const fixture = assemble(guest('mov $39,%eax; syscall; mov $0,%edi\n'
    +'.rept 12\ninc %edi\n.endr\nmov $60,%eax; syscall'));
  const direct = bootDirect(module, fixture.elf, () => assert.fail('unexpected output'));
  direct.enableEntry();
  assert.equal(direct.run(2).code, 0);
  assert.equal(direct.run(3).code, 0);
  assert.equal(direct.context().gpr[7], 2n);
  assert.equal(direct.entryWork().retired, 4n);
  const ptr = wasmNumber(owner(),'sods_program_address',direct.context().pc,2n,1);
  assert.notEqual(ptr, -1);
  const bytes = new Uint8Array(wasmMemory(owner()).buffer, ptr >>> 0, 2);
  assert.deepEqual([...bytes], [0xff,0xc7]);
  bytes[1] = 0xcf; // DEC %edi, in the place of one real INC.
  const stop = direct.run(13);
  assert.equal(stop.exit, 10);
  assert.equal(direct.entryWork().retired, 4n);
  assert.equal(direct.work().units, 17n);
});


test('certified register spans survive ordinary stack effects and the real write checkpoint', async t => {
  const fixture = assemble(guest(
    'mov $1,%eax; push %rax; pop %rax; mov $1,%edi; lea text(%rip),%rsi; mov $1,%edx; syscall\n'
    +'.rept 3072\nnop\n.endr\n'
    +'mov $60,%eax; mov $37,%edi; syscall\ntext: .ascii "p"'
  ));
  const linux = spawnSync(fixture.file, [], {env:{}});
  assert.equal(linux.status, 37);
  const {peers:linked,owner}=captureDirect(t);
  const direct = await openDirect(module), actual: Buffer[] = [];
  assert.equal(await direct(fixture.elf, (fd: number, bytes: Uint8Array) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), 37);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.deepEqual(linked, []);
  // Neither stack operation retires in the entry path. Both register
  // spans surrounding them and the post-write repetition use that path.
  assert.equal(wasmWord(owner(),'sods_work',35), 3078n);
  assert.equal(wasmWord(owner(),'sods_work',0), 3082n);
});

test('a live load and spill do not remove the following certified register corridor', async t => {
  const fixture = assemble(guest(
    'mov $37,%ebx; sub $8,%rsp; mov %rbx,(%rsp); mov (%rsp),%rbx; mov %rbx,(%rsp)\n'
    +'.rept 3072\nnop\n.endr\n'
    +'mov $1,%eax; mov $1,%edi; lea text(%rip),%rsi; mov $1,%edx; syscall\n'
    +'mov $60,%eax; mov %ebx,%edi; syscall\ntext: .ascii "v"'
  ));
  const linux = spawnSync(fixture.file, [], {env:{}});
  assert.equal(linux.status, 37);
  const {peers:linked,owner}=captureDirect(t);
  const launch = await openDirect(module), actual: Buffer[] = [];
  assert.equal(await launch(fixture.elf, (fd: number, bytes: Uint8Array) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), linux.status);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.deepEqual(linked, []);
  assert.equal(wasmWord(owner(),'sods_work',35), 3080n);
  assert.equal(wasmWord(owner(),'sods_work',0), 3085n);
});

test('an ordinary inaccessible load stops the corridor before later register effects', () => {
  const fixture = assemble(guest(
    'mov $37,%eax; mov $0x506000,%edi; mov (%rdi),%r8; '
    +'mov %eax,%edi; mov $60,%eax; syscall'
  ));
  const linux = spawnSync(fixture.file, [], {env:{}});
  assert.equal(linux.signal, 'SIGSEGV');
  const noOutput = () => assert.fail('unexpected output');
  const direct = bootDirect(module, fixture.elf, noOutput);
  const reference = instantiate(module, noOutput, {});
  reference.load(fixture.elf, {argv:['guest'], env:[], random:new Uint8Array(16)});
  direct.enableEntry();
  for (const budget of [1, 1, 3]) {
    assert.deepEqual(direct.run(budget), reference.run(budget));
    assert.deepEqual(direct.context(), reference.context());
    assert.equal(direct.work().retired, reference.work().retired);
  }
  assert.equal(direct.entryWork().retired, 2n);
  assert.equal(direct.context().gpr[0], 37n);
});

test('a certified private write still returns the real Linux EFAULT before exit', async () => {
  const fixture = assemble(guest(
    'mov $1,%eax; mov $1,%edi; mov $0x506000,%esi; mov $1,%edx; syscall; '
    +'cmp $-14,%rax; jne wrong; mov $37,%edi; mov $60,%eax; syscall; '
    +'wrong: mov $81,%edi; mov $60,%eax; syscall'
  ));
  const linux = spawnSync(fixture.file, [], {env:{}});
  assert.equal(linux.status, 37);
  assert.equal(linux.stdout.length, 0);
  const launch = await openDirect(module);
  assert.equal(await launch(fixture.elf, () => assert.fail('unexpected output'), options), linux.status);
});

test('certified write and exit bypass only a private, nonpublishing graph', async t => {
  const linux = spawnSync(demo.file, [], {env:{}});
  const state: {older: boolean; called: boolean; cuts: GraphReceipt[]} =
    {older:false,called:false,cuts:[]};
  mockInstance(t,(_module,_imports,instantiate)=>{
    const instance=instantiate(), e=instance.exports;
    if (!isDirect(e)) return instance;
    return { exports: {
      ...e,
      ...(state.older ? {sods_private_recipe_retention: undefined} : {}),
      sods_run_snapshot(budget: number, cooperative: number, writer: number) {
        const stop=wasmNumber(e,'sods_run_snapshot',budget,cooperative,writer);
        if (state.called) {
          state.cuts.push({
            starts:wasmWord(e,'sods_work',27),graph:wasmWord(e,'sods_work',11),retired:wasmWord(e,'sods_work',0),
          });
        }
        return stop;
      },
    }};
  });
  const launch = await openDirect(module);
  let exactRetired: bigint | undefined;
  for (const older of [false,true]) {
    state.older=older;
    state.called=false;
    state.cuts=[];
    const bytes: Buffer[] = [];
    assert.equal(await launch(demo.elf, (fd: number, out: Uint8Array) => {
      assert.equal(fd,1); state.called=true;
      bytes.push(Buffer.from(out)); return out.length;
    }, options), linux.status);
    assert.deepEqual(Buffer.concat(bytes), linux.stdout);
    const first=state.cuts[0], last=state.cuts.at(-1);
    assert(first && last);
    exactRetired ??= first.retired;
    assert.equal(first.retired, exactRetired);
    if (older) {
      assert.ok(first.starts > 0n && first.graph > 0n);
    } else {
      assert.equal(first.starts, 0n);
      assert.equal(first.graph, 0n);
      assert.equal(last.starts, 0n);
      assert.equal(last.graph, 0n);
    }
  }
});

test('a short positive write preserves the next real countdown and its retirement', async t => {
  const fixture = assemble(guest(
    'mov $1,%eax; mov $1,%edi; lea text(%rip),%rsi; mov $3,%edx; syscall; '
    +'cmp $1,%rax; jne wrong; mov $8193,%ecx; xor %eax,%eax; '
    +'again: add $1,%eax; dec %ecx; jnz again; cmp $8193,%eax; jne wrong; '
    +'mov $60,%eax; mov $37,%edi; syscall; '
    +'wrong: mov $60,%eax; mov $81,%edi; syscall; text: .ascii "abc"'
  ));
  let older=false;
  let captured: WebAssembly.Exports | undefined;
  mockInstance(t,(_module,_imports,instantiate)=>{
    const instance=instantiate();
    if (!isDirect(instance.exports)) return instance;
    captured=instance.exports;
    return older ? {exports:{...captured,sods_private_recipe_retention:undefined}} : instance;
  });
  const owner=()=>{
    assert(captured,'expected the real owner');
    return captured;
  };
  const run = await openDirect(module);
  let exact: readonly bigint[] | undefined;
  for (const old of [false,true]) {
    older=old;
    const offered: Buffer[] = [];
    assert.equal(await run(fixture.elf, (fd: number, b: Uint8Array) => {
      assert.equal(fd, 1);
      offered.push(Buffer.from(b));
      return 1;
    }, options), 37);
    assert.deepEqual(offered, [Buffer.from('abc')]);
    const retirement = [wasmWord(owner(),'sods_work',0), wasmWord(owner(),'sods_work',10)];
    exact ??= retirement;
    assert.deepEqual(retirement, exact);
  }
});

test('a grant ending exactly before the certified syscall does not write early', () => {
  const actual: Write[] = [], expected: Write[] = [];
  const direct = bootDirect(module, demo.elf, receive(actual));
  const reference = instantiate(module, receive(expected), {});
  reference.load(demo.elf, {argv:['guest'],env:[],random:new Uint8Array(16)});
  direct.enableEntry();
  let k = 0;
  for (const fuel of [9, 0, 1, 3]) {
    assert.deepEqual(direct.run(fuel), reference.run(fuel));
    assert.deepEqual(direct.context(), reference.context());
    assert.equal(direct.work().retired, reference.work().retired);
    assert.equal(direct.work().units, reference.work().units);
    assert.deepEqual(actual, expected);
    assert.equal(actual.length, k++ < 2 ? 0 : 1);
  }
});

test('repeated register slices and carry state match Linux and the plain executor at every cut', async () => {
  const flagMask = 0x8d5n; // CF, PF, AF, ZF, SF and OF.
  const logicalFlags = flagMask & ~0x10n; // AF is not defined by logical operations.
  const forms: readonly (readonly [instruction: string, bits: number, flags?: bigint])[] = [
    ['mov %ah,%al',8], ['mov %al,%ah',8], ['mov %ax,%ax',16],
    ['mov %eax,%eax',32], ['mov %rbx,%rax',64],
    ['cmp %eax,%eax',32], ['cmp %ah,%al',8], ['test %eax,%eax',32,logicalFlags],
    ['add %rax,%rax',64], ['add %al,%ah',8], ['sub %eax,%eax',32],
    ['xor %ax,%ax',16,logicalFlags], ['and %ah,%al',8,logicalFlags], ['or %rax,%rax',64,logicalFlags],
    ['adc %ah,%ah',8], ['adc %ax,%ax',16], ['adc %eax,%eax',32], ['adc %rax,%rax',64],
    ['adc %al,%ah',8], ['adc %rbx,%rax',64], ['sbb %rax,%rax',64], ['sbb %ah,%al',8],
    ['inc %ah',8], ['dec %ax',16], ['neg %eax',32], ['not %rax',64],
  ];
  const launch=await openDirect(module);
  for (const [instruction,bits,flags=flagMask] of forms) {
    // Cuts bracket the operand width and the carry-inclusive rotation width.
    const cuts=[1,2,3,bits,bits+1,bits+2,bits+3];
    const repetitions=cuts.reduce((sum,cut)=>sum+cut,0);
    const fixture=assemble(guest([
      'movabs $0x8081828384858687,%rax; movabs $0xf1e2d3c4b5a69728,%rbx',
      'cmp $1,%rax; stc',
      `.rept ${repetitions}\n${instruction}\n.endr`,
      // Preserve the output registers across the first host boundary.
      'mov %rax,%r12; mov %rbx,%r13; mov $39,%eax; syscall',
      'pushfq; pop %r14; mov %r12,out(%rip); mov %r13,out+8(%rip); mov %r14,out+16(%rip)',
      'mov $1,%eax; mov $1,%edi; lea out(%rip),%rsi; mov $24,%edx; syscall',
      'mov $37,%edi; mov $60,%eax; syscall',
    ].join('\n'),'.data\nout:.zero 24'));
    const linux=spawnSync(fixture.file,[],{env:{},timeout:2000});
    assert.ifError(linux.error);
    assert.equal(linux.status,37,instruction);
    assert.equal(linux.stdout.length,24,instruction);

    const output: Write[]=[], reference: Write[]=[];
    const direct=bootDirect(module,fixture.elf,receive(output));
    direct.enableEntry();
    const raw=instantiate(module,receive(reference),{});
    raw.load(fixture.elf,{argv:['guest'],env:[],random:new Uint8Array(16)});
    assert.equal(direct.entryWork().emitted,0n);
    for (const grant of [4,0,...cuts]) {
      assert.deepEqual(direct.run(grant),raw.run(grant),instruction);
      assert.deepEqual(direct.context(),raw.context(),instruction);
      assert.equal(direct.work().retired,raw.work().retired,instruction);
      assert.equal(direct.work().units,raw.work().units,instruction);
    }
    assert.equal(direct.entryWork().retired,BigInt(4+repetitions),instruction);
    assert.deepEqual(direct.run(64),raw.run(64),instruction);
    assert.equal(direct.run(1).exit,37,instruction);
    assert.deepEqual(output,reference,instruction);

    const fromSdk: Write[]=[];
    assert.equal(await launch(fixture.elf,receive(fromSdk),options),37,instruction);
    assert.deepEqual(fromSdk,output,instruction);
    assert.equal(output.length,1,instruction);
    assert.equal(output[0][0],1,instruction);
    const data=output[0][1];
    assert.deepEqual(data.subarray(0,16),linux.stdout.subarray(0,16),instruction);
    assert.equal(data.readBigUInt64LE(16)&flags,linux.stdout.readBigUInt64LE(16)&flags,instruction);
  }
});
