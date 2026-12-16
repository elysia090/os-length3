import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import {assemble, guest, translator} from './native-oracle.mjs';
import {bootDirect} from './branch-dag/direct-owner.mjs';
import {instantiate} from '../../src/engine.mjs';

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
  assert.ok(direct.work().tier1Retired>50000n);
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
  assert.equal(direct.work().tier1Retired,6n);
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
    assert.ok(direct.work().tier1Retired>0n);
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
      assert.equal(direct.work().tier1Retired, BigInt((131072 - 1) * lap));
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
