import assert from 'node:assert/strict';
import {test} from 'node:test';
import {createElfRunner} from '../../src/index.mjs';
import {assemble, module} from './support.mjs';

const launch = await createElfRunner(module);
const laps = 16391;
const cases = [
  ['addsd', '0x3fb999999999999a', '0x3fc999999999999a', 0x1fa0],
  ['addsd', '0x3fd0000000000000', '0x3fe8000000000000', 0x1f80],
  ['addsd', '0x4340000000000000', '0x3ff0000000000000', 0x1fa0],
  ['addsd', '0x433ffffffffffffc', '0x3ff0000000000000', 0x1fa0],
  ['subsd', '0xbfd0000000000000', '0x3fe8000000000000', 0x1f80],
  ['mulsd', '0x3fe8000000000000', '0x3ff0000000000000', 0x1f80],
  ['divsd', '0x3fe8000000000000', '0x3ff0000000000000', 0x1f80],
  ['mulsd', '0x3fe8000000000000', '0x3ff0000000400000', 0x1fa0],
  ['divsd', '0x3fe8000000000000', '0x3ff0000000400000', 0x1fa0],
];

test('binary64 countdowns preserve serial rounding, precision, high lane and exact budget cuts', async t => {
  for (const [op, a, b, mxcsr] of cases) {
    const {bytes, native, symbols} = await assemble(`
      movdqu base(%rip),%xmm15
      movsd delta(%rip),%xmm8
      mov $${laps},%ecx
    header:
      ${op} %xmm8,%xmm15
      dec %ecx
      jnz header
      pushfq
      sub $24,%rsp
      movdqu %xmm15,(%rsp)
      stmxcsr 16(%rsp)
      movl $0,20(%rsp)
      mov $1,%eax; mov $1,%edi; mov %rsp,%rsi; mov $32,%edx; syscall
      mov $60,%eax; mov $37,%edi; syscall
    .section .rodata
    .balign 16
    base: .quad ${a},0x0123456789abcdef
    delta: .quad ${b}
    `);
    const Instance = WebAssembly.Instance;
    const actual = [];
    let owner, hot, cuts = 0;
    t.mock.method(WebAssembly, 'Instance', function (...args) {
      const instance = new Instance(...args);
      const e = instance.exports;
      if (!e.sods_run_snapshot) return instance;
      owner = e;
      return {exports: {...e, sods_run_snapshot(grant, ...a) {
        if (hot && grant && cuts < 15) grant = Math.min(grant, [1,2,3,4,5,7,11][cuts++ % 7]);
        const stop = e.sods_run_snapshot(grant, ...a);
        if (stop === 6) hot = e.sods_pc();
        return stop;
      }}};
    });
    try {
      assert.equal(native.status, 37);
      assert.equal(native.stdout.readBigUInt64LE(8), 0x0123456789abcdefn);
      assert.equal(native.stdout.readUInt32LE(16), mxcsr);
      assert.equal(await launch(bytes, (fd, b) => {
        assert.equal(fd, 1); actual.push(Buffer.from(b)); return b.length;
      }, {randomBytes: new Uint8Array(16)}), 37);
      assert.deepEqual(Buffer.concat(actual), native.stdout);
      assert.equal(hot, symbols.get('header'));
      assert.equal(cuts, 15);
      assert.equal(owner.sods_work(9), BigInt((laps - 1) * 3));
      assert.equal(owner.sods_work(0), owner.sods_work(10));
    } finally {
      t.mock.restoreAll();
    }
  }
});

test('an out-of-domain result leaves the exact pending arithmetic instruction untouched', async t => {
  const {bytes, symbols} = await assemble(`
    movsd value(%rip),%xmm15
    movsd value(%rip),%xmm8
    mov $40000,%ecx
  header:
    addsd %xmm8,%xmm15
    dec %ecx
    jnz header
    mov $37,%edi; mov $60,%eax; syscall
  .section .rodata
  value: .quad 0x7fb0000000000000
  `, false, false);
  const Instance = WebAssembly.Instance;
  let owner;
  t.mock.method(WebAssembly, 'Instance', function (...args) {
    const instance = new Instance(...args);
    if (instance.exports.sods_run_snapshot) owner = instance.exports;
    return instance;
  });
  try {
    await assert.rejects(launch(bytes, () => assert.fail('no output'), {
      randomBytes: new Uint8Array(16),
    }), /guest execution stopped \(3\)/);
    assert.equal(owner.sods_pc(), symbols.get('header'));
    assert.equal(owner.sods_register(1), 39986n);
    assert.equal(BigInt.asUintN(64, owner.sods_context_word(20 + 2 * 15)), 0x7fee000000000000n);
    assert.equal(owner.sods_context_word(19), 0x1f80n);
    assert.equal(owner.sods_work(0), 45n);
    assert.equal(owner.sods_work(10), 46n);
  } finally {
    t.mock.restoreAll();
  }
});
