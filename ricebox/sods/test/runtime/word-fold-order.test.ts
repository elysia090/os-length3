import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/sdk/index.ts';
import {bootDirect} from './branch-dag/direct-owner.ts';
import {assemble, instantiate, module} from './support.ts';

function fixture(count: number, offset: number, advanceFirst: boolean, lea: boolean, dword: boolean) {
  const acc = 'add %rdx,%rax';
  const update = lea ? 'lea 8(%rsi),%rsi' : 'add $8,%rsi';
  const initialCount = BigInt(count) | (dword ? 0x8000000100000000n : 0n);
  const setup = [
    'lea source+' + offset + '(%rip),%rsi', 'xor %eax,%eax',
    'mov $-2,%rdx', 'mov $' + initialCount + ',%rcx', 'stc',
  ];
  const loop = [
    'mov (%rsi),%rdx', ...(advanceFirst ? [update, acc] : [acc, update]),
    'dec %' + (dword ? 'ecx' : 'rcx'), 'jnz head',
  ];
  const report = [
    'pushfq', 'push %rsi', 'push %rdx', 'push %rax', 'push %rcx',
    'mov %rsp,%rsi', 'mov $40,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
    'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ];
  return {setup, loop, report, code: [
    ...setup, 'head:', ...loop, 'done:', ...report, '.section .rodata',
    '.balign 4096', 'source:', '.fill ' + (count * 8 + offset) + ',1,0xff',
  ]};
}

const sizes = [
  {count: 1024, offset: 0, dword: true},
  {count: 1027, offset: 3, dword: false},
];
for (const advanceFirst of [false, true]) {
  for (const lea of [false, true]) {
    const title = 'word sum: ' + (lea ? 'LEA' : 'ADD') + (advanceFirst ? ' before sum' : ' after sum');
    test(title, async () => {
      const run = await openDirect(module);
      for (const {count, offset, dword} of sizes) {
        const {setup, loop, report, code} = fixture(count, offset, advanceFirst, lea, dword);
        const {bytes, symbols, native} = await assemble(code.join('\n'));
        assert.ifError(native.error);
        assert.equal(native.status, 37);
        const carry = advanceFirst || lea ? 1n : 0n;
        assert.equal(native.stdout.length, 40);
        // Summing -1 repeatedly from zero makes the total modulo 2^64
        // insufficient for CF. The last ADD of -1 actually carries.
        assert.equal(native.stdout.readBigUInt64LE(8), BigInt.asUintN(64, -BigInt(count)));
        assert.equal(native.stdout.readBigUInt64LE(32) & 1n, carry);
        const output: Buffer[] = [];
        const write = (fd: number, data: Uint8Array) => {
          assert.equal(fd, 1);
          output.push(Buffer.from(data));
          return data.length;
        };
        assert.equal(await run(bytes, write, {randomBytes: new Uint8Array(16)}), native.status);
        assert.deepEqual(Buffer.concat(output), native.stdout);

        output.length = 0;
        const owner = bootDirect(module, bytes, write);
        owner.enableEntry();
        owner.linkedEntries();
        const reference = instantiate(module, () => assert.fail());
        reference.load(bytes);
        assert.equal(owner.run(setup.length + 1, true).code, 6);
        assert.equal(owner.context().pc, symbols.get('head'));
        assert.equal(owner.executionUnits(), BigInt(setup.length));
        const peer = new WebAssembly.Module(owner.pendingModule());
        assert.deepEqual(WebAssembly.Module.imports(peer), [{module: 'engine', name: 'stack', kind: 'function'}]);
        assert.ok(await owner.compilePending());
        assert.equal(reference.run(setup.length).code, 0);
        assert.deepEqual(owner.context(), reference.context());

        const before = owner.work();
        const full = 17 * loop.length;
        assert.deepEqual(owner.run(full, true), reference.run(full));
        assert.deepEqual(owner.context(), reference.context());
        assert.equal(owner.context().rflags & 1n, carry);
        for (const grant of [0, ...loop.map(() => 1)]) {
          assert.deepEqual(owner.run(grant, true), reference.run(grant));
          assert.deepEqual(owner.context(), reference.context());
        }
        const afterCuts = owner.work();
        assert.equal(afterCuts.compiledRetired - before.compiledRetired, BigInt(full + loop.length));
        assert.equal(owner.run(count * loop.length - full - loop.length, true).code, 0);
        const after = owner.work();
        assert.equal(owner.context().pc, symbols.get('done'));
        assert.equal(owner.context().rflags & 1n, carry);
        assert.equal(after.compiledRetired - before.compiledRetired, BigInt(count * loop.length));
        assert.equal(after.compiledEntries - afterCuts.compiledEntries, 1n);
        assert.equal(after.regionBuilds, before.regionBuilds);
        assert.equal(after.placementHits, before.placementHits);
        assert.equal(owner.run(report.length, true).code, 0);
        assert.equal(owner.run(report.length, true).exit, native.status);
        assert.deepEqual(Buffer.concat(output), native.stdout);
      }
    });
  }
}

test('a split word still stops on the load before either reordered effect', async () => {
  const run = await openDirect(module);
  // The last three readable bytes belong to a normal ELF page. The load
  // crosses into an unmapped page, either immediately or after two laps.
  for (const lea of [false, true]) {
    for (const done of [0, 2]) {
      const offset = 4093 - done * 8;
      const count = done + 1;
      const {setup, loop, code} = fixture(count, offset, true, lea, false);
      code[code.length - 1] = '.fill 4096,1,0xff';
      const {bytes, symbols, native} = await assemble(code.join('\n'));
      assert.ifError(native.error);
      assert.equal(native.signal, 'SIGSEGV');
      const write = () => assert.fail('a stopped load must not produce output');
      await assert.rejects(run(bytes, write, {randomBytes: new Uint8Array(16)}), /guest execution stopped \(2\)/);
      const owner = bootDirect(module, bytes, write);
      owner.enableEntry();
      owner.linkedEntries();
      const reference = instantiate(module, write);
      reference.load(bytes);
      assert.equal(owner.run(setup.length + 1, true).code, 6);
      assert.ok(await owner.compilePending());
      assert.equal(reference.run(setup.length).code, 0);
      const grant = count * loop.length;
      const stop = owner.run(grant, true);
      assert.deepEqual(stop, reference.run(grant));
      assert.equal(stop.code, 2);
      assert.equal(stop.pc, symbols.get('head'));
      assert.equal(stop.fault, symbols.get('source')! + 4096n);
      assert.deepEqual(owner.context(), reference.context());
      assert.equal(owner.register(0), BigInt.asUintN(64, -BigInt(done)));
      assert.equal(owner.register(1), BigInt(count - done));
      assert.equal(owner.register(2), BigInt.asUintN(64, done ? -1n : -2n));
      assert.equal(owner.register(6), symbols.get('source')! + 4093n);
      assert.equal(owner.work().compiledRetired, BigInt(done * loop.length));
    }
  }
});
