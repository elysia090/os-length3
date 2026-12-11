import assert from 'node:assert/strict';
import {test} from 'node:test';
import {assemble, instantiate, module} from './runtime/support.mjs';
import {preparationProfile} from '../src/learning.mjs';

test('the landing decoder uses its own preparation vocabulary', () => {
  const {exports} = new WebAssembly.Instance(module, {io: {write: () => assert.fail('unexpected write')}});
  const contract = exports.sods_program_contract();
  assert.equal(contract, 0x20145102);
  assert.equal(preparationProfile(contract), 'S20JQ002');
  assert.equal(preparationProfile(0x20145101), 'S20JQ001');
  assert.equal(preparationProfile(1), 'SDLEARN1');
  assert.equal(preparationProfile(0x20145103), undefined);
});

test('a full ENDBR64 retires once with the same observable state as a four-byte NOP', async () => {
  for (const landing of ['.byte 0x0f, 0x1f, 0x40, 0', 'endbr64']) {
    const input = await assemble(`movabs $0x31415926abcdef01, %r13
      mov $0x7fffffff, %eax
      add $1, %eax
      ${landing}
      mov $37, %edi
      mov $60, %eax
      syscall`);
    assert.equal(input.native.signal, null);
    assert.equal(input.native.status, 37);
    const engine = instantiate(module, () => assert.fail('unexpected write'));
    engine.load(input.bytes);
    assert.equal(engine.run(3).code, 0);
    const before = engine.context(), work = engine.work();
    assert.equal(before.gpr[13], 0x31415926abcdef01n);
    assert.notEqual(before.rflags & (1n << 11n), 0n);
    assert.equal(engine.run(1).code, 0);
    assert.deepEqual(engine.context(), {...before, pc: before.pc + 4n});
    const after = engine.work();
    assert.equal(after.fetched - work.fetched, 4n);
    assert.equal(after.decoded - work.decoded, 1n);
    assert.equal(after.retired - work.retired, 1n);
    assert.equal(engine.run(3).exit, 37);
  }
});

test('only the selected three-byte prefix fetches the missing fourth byte at a page end', async () => {
  for (const [bytes, expectedCode] of [
    [[0xf3, 0x0f, 0x1e], 2],
    [[0x0f, 0x1e], 3],
    [[0xf3, 0xf3, 0x0f, 0x1e], 3],
  ]) {
    const input = await assemble(`jmp landing
      .balign 4096, 0x90
      .fill ${4096 - bytes.length}, 1, 0x90
      landing: .byte ${bytes.join(',')}`, false, false);
    const engine = instantiate(module, () => assert.fail('unexpected write'));
    engine.load(input.bytes);
    assert.equal(engine.run(1).code, 0);
    const before = engine.context(), work = engine.work();
    assert.equal(before.pc, input.symbols.get('landing'));
    const stop = engine.run(1);
    assert.equal(stop.code, expectedCode);
    if (expectedCode === 2) assert.equal(stop.fault, before.pc + BigInt(bytes.length));
    assert.deepEqual(engine.context(), before);
    assert.equal(engine.work().fetched - work.fetched, BigInt(bytes.length));
    assert.equal(engine.work().retired, work.retired);
  }
});
