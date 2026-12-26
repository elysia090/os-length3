import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/sdk/index.ts';
import {bootDirect} from './branch-dag/direct-owner.ts';
import {captureDirect, wasmWord} from './startup-observation.ts';
import {assemble, instantiate, module} from './support.ts';

const count = 4096;
const setup = ['lea source(%rip),%rsi', 'lea target(%rip),%rdi', 'mov $' + count + ',%ecx', 'stc'];
const report = [
  'pushfq', 'push %rsi', 'push %rdi', 'push %rax', 'push %rcx',
  'mov %rsp,%rsi', 'mov $40,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
  'lea target(%rip),%rsi', 'mov $' + count * 8 + ',%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
  'mov $37,%edi', 'mov $60,%eax', 'syscall',
  '.section .rodata', '.balign 4096', 'source:', '.set value,1', '.rept ' + count,
  '.quad value', '.set value,value+137', '.endr',
  // Split one store at every page boundary without splitting its source.
  '.bss', '.balign 4096', '.skip 3', 'target: .skip ' + count * 8,
];

const orders = [
  ['store', 'source', 'destination'],
  ['store', 'destination', 'source'],
  ['source', 'store', 'destination'],
] as const;

for (const order of orders) {
  test('one word-copy span, including cuts: ' + order.join(' / '), async t => {
    const run = await openDirect(module);
    const observed = captureDirect(t);
    for (const src of ['add $8,%rsi', 'lea 8(%rsi),%rsi']) {
      for (const dst of ['add $8,%rdi', 'lea 8(%rdi),%rdi']) {
        const effect = {source: src, destination: dst, store: 'mov %rax,(%rdi)'};
        const loop = ['mov (%rsi),%rax', ...order.map(key => effect[key]), 'dec %ecx', 'jnz head'];
        const {bytes, native, symbols} = await assemble(
          [...setup, 'head:', ...loop, 'done:', ...report].join('\n'));
        assert.ifError(native.error);
        assert.equal(native.status, 37);
        assert.equal(native.stdout.length, 40 + 8 * count);
        const chunks: Buffer[] = [];
        const sink = (fd: number, data: Uint8Array) => {
          assert.equal(fd, 1);
          chunks.push(Buffer.from(data));
          return data.length;
        };
        assert.equal(await run(bytes, sink, {randomBytes: new Uint8Array(16)}), native.status);
        assert.deepEqual(Buffer.concat(chunks), native.stdout);
        const remaining = (count - 1) * loop.length;
        assert.equal(wasmWord(observed.owner(), 'sods_work', 9), BigInt(remaining));

        // The first taken backedge supplies the proof. Compare every cut
        // with ordinary single steps, then finish in one real Direct grant.
        chunks.length = 0;
        const owner = bootDirect(module, bytes, sink);
        owner.enableEntry();
        owner.linkedEntries();
        const reference = instantiate(module, () => assert.fail());
        reference.load(bytes);
        const first = setup.length + loop.length;
        assert.equal(owner.run(first, true).code, 6);
        assert.equal(owner.context().pc, symbols.get('head'));
        assert.ok(await owner.compilePending());
        assert.equal(reference.run(first).code, 0);
        assert.deepEqual(owner.context(), reference.context());
        for (const grant of [0, 2 * loop.length, ...loop.map(() => 1)]) {
          assert.deepEqual(owner.run(grant, true), reference.run(grant));
          assert.deepEqual(owner.context(), reference.context());
        }
        const before = owner.work();
        const budget = remaining - 3 * loop.length;
        assert.equal(owner.run(budget, true).code, 0);
        const after = owner.work();
        assert.equal(owner.context().pc, symbols.get('done'));
        assert.equal(after.compiledRetired, BigInt(remaining));
        assert.equal(after.compiledEntries - before.compiledEntries, 1n);
        assert.equal(after.placementHits, before.placementHits);
        assert.equal(after.regionBuilds, before.regionBuilds);
        // Each write is a cooperative stop, then the real exit follows.
        assert.equal(owner.run(report.length, true).code, 0);
        assert.equal(owner.run(report.length, true).code, 0);
        assert.equal(owner.run(report.length, true).exit, native.status);
        assert.deepEqual(Buffer.concat(chunks), native.stdout);
      }
    }
  });
}
