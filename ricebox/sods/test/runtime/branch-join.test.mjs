// Capture the real SDK region. Verify its complete and partial laps against
// eager guest steps, including every legal interior cursor and both exits.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {createElfRunner, createFixedImageCompiler, createImageCompiler, runImage} from '../../src/index.mjs';
import {assemble, module} from './support.mjs';
import {instructions} from './register-loop/shape.mjs';

const exit = `
normal:
    jmp report
early:
    mov $71,%ebx
report:
    pushfq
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

const head = 'cmp $3,%ecx; je early';
const arms = 'test $1,%eax; jz even; add %ebx,%eax; jmp tail; even: add $1,%eax';

async function capture(t, body, mode = 'direct') {
  const elf = await assemble(`
    mov $100000,%ecx
    mov $-1,%eax
    mov $3,%ebx
loop:
    ${body}
tail:
    dec %ecx
    jnz loop
    ${exit}`);
  assert.equal(elf.native.status, 37);
  const create = mode === 'fixed' ? createFixedImageCompiler : createImageCompiler;
  const image = mode === 'direct' ? undefined : (await create(module))(elf.bytes);
  const launch = image
    ? (_, write, options) => runImage(mode === 'raw' ? image.bytes : image, write, options)
    : await createElfRunner(module);
  const compile = WebAssembly.compile;
  const Instance = WebAssembly.Instance;
  let owner;
  const regions = [], chunks = [];
  // Private regions can be built synchronously. Both constructors
  // consume the same guest-dependent bytes before the next bind.
  const Module = WebAssembly.Module;
  function record(module, bytes) {
    if (Module.imports(module).some(i => i.module === 'engine' && i.name === 'memory')) {
      regions.push(Buffer.from(bytes));
    }
  }
  WebAssembly.Module = new Proxy(Module, {
    construct(target, args) {
      const module = Reflect.construct(target, args);
      record(module, args[0]);
      return module;
    },
  });
  t.mock.method(WebAssembly, 'compile', function(source, ...args) {
    record(new Module(source), source);
    return Reflect.apply(compile, WebAssembly, [source, ...args]);
  });
  t.mock.method(WebAssembly, 'Instance', function(...args) {
    const instance = new Instance(...args);
    if (instance.exports.sods_run_snapshot) owner = instance.exports;
    return instance;
  });
  try {
    const status = await launch(elf.bytes, (fd, bytes) => {
      assert.equal(fd, 1);
      chunks.push(Buffer.from(bytes));
      return bytes.length;
    }, {randomBytes: new Uint8Array(16)});
    assert.equal(status, 37);
    assert.deepEqual(chunks, [elf.native.stdout]);
    assert.equal(owner.sods_work(0), owner.sods_work(10));
    return {regions, symbols: elf.symbols, retired: owner.sods_work(0), entryRetired: owner.sods_work(35)};
  } finally {
    WebAssembly.Module = Module;
    t.mock.restoreAll();
  }
}

test('a register diamond gets one whole-lap program through every SDK entry', async t => {
  let program;
  for (const mode of ['direct', 'image', 'fixed', 'raw']) {
    const {regions, retired} = await capture(t, arms, mode);
    assert.equal(retired, 550016n, mode);
    assert.equal(regions.length, 1, mode);
    const [region] = regions;
    assert.equal(instructions(region).operations.filter(i => i.op === 0x6e).length, 1, mode);
    program ??= region;
    assert.deepEqual(region, program, mode);
  }
});

// These guests use only dword arithmetic. Recompute the status bits eagerly.
function alu(state, kind, lhs, rhs) {
  const a = BigInt.asUintN(32, lhs), b = BigInt.asUintN(32, rhs);
  const op = (x, y) => kind === 'test' ? x & y : kind === 'add' ? x + y : x - y;
  const raw = op(a, b), result = BigInt.asUintN(32, raw);
  const signed = op(BigInt.asIntN(32, a), BigInt.asIntN(32, b));
  const parity = (result & 255n).toString(2).replaceAll('0', '').length % 2 === 0;
  const overflow = signed !== BigInt.asIntN(32, result);
  const carry = kind === 'dec' ? state.flags & 1n : BigInt(result !== raw);
  const aux = kind === 'test' ? 0n : (a ^ b ^ result) & 16n;
  state.flags = (state.flags & ~0x8d5n) | carry | (parity ? 4n : 0n) | aux |
    (result === 0n ? 64n : 0n) | (result >> 31n << 7n) | (overflow ? 2048n : 0n);
  return result;
}

function step(s) {
  const zero = (s.flags & 64n) !== 0n;
  s.last = s.op;
  switch (s.op++) {
    case 0: alu(s, 'cmp', s.r[1], 3n); break;
    case 1: if (zero) s.op = 10; break;
    case 2: alu(s, 'test', s.r[0], 1n); break;
    case 3: if (zero) s.op = 6; break;
    case 4: s.r[0] = alu(s, 'add', s.r[0], s.r[3]); break;
    case 5: s.op = 7; break;
    case 6: s.r[0] = alu(s, 'add', s.r[0], 1n); break;
    case 7: s.r[1] = alu(s, 'dec', s.r[1], 1n); break;
    case 8: if (!zero) s.op = 0; break;
    default: assert.fail('stepped past an exit');
  }
}

async function checkCuts(region, pcs, length, advance) {
  const memory = new WebAssembly.Memory({initial: 1});
  const {instance} = await WebAssembly.instantiate(region, {engine: {memory}});
  const {run, resume} = instance.exports;
  assert.equal(typeof resume, 'function');
  const ram = Buffer.from(memory.buffer, 0, 512);
  const frame = 64, cpu = 256, entry = pcs[0];
  for (let start = 0; start < length; ++start) {
    for (const x of [0n, 1n, 0x7fffffffn, 0xffffffffn]) {
      for (const count of [0n, 1n, 2n, 3n, 4n, 9n, 0x80000000n]) {
        for (const flags of [0x202n, 0xad7n, 0x303n]) {
          ram.fill(0x5a);
          ram.writeUInt32LE(cpu, frame);
          ram.writeUInt32LE(start, frame + 8);
          ram.writeUInt32LE(Number(pcs[start] - entry), frame + 12);
          const r = Array.from({length: 16}, (_, i) => BigInt(i + 1));
          r[0] = x;
          r[1] = (0xbadc0ffen << 32n) | count;
          r[3] = 3n;
          const s = {op: start, flags, r};
          function publish(out) {
            r.forEach((v, i) => out.writeBigUInt64LE(v, cpu + 8 * i));
            out.writeBigUInt64LE(pcs[s.op], cpu + 128);
            out.writeBigUInt64LE(s.flags, cpu + 136);
            if (s.last !== undefined) out.writeBigUInt64LE(pcs[s.last], frame + 16);
          }
          publish(ram);
          const initial = Buffer.from(ram), expected = Buffer.from(ram);
          let completed = 0;
          for (let grant = 0; grant <= 66; ++grant) {
            if (s.op < length && completed < grant) {
              advance(s);
              ++completed;
            }
            initial.copy(ram);
            publish(expected);
            const actual = (start ? resume : run)(frame, grant);
            assert.equal(actual, completed);
            assert.ok(ram.equals(expected), 'full frame at ' + [start, x, count, flags, grant]);
          }
        }
      }
    }
  }
}

test('a diamond with an early exit settles every cursor, budget, carry and last PC', async t => {
  const {regions, symbols, retired} = await capture(t, head + '; ' + arms);
  assert.equal(retired, 749996n); // 99997 full laps, then CMP and JE
  assert.equal(regions.length, 1);
  assert.deepEqual(instructions(regions[0]).tables, [9]);
  const entry = symbols.get('loop');
  const pcs = [0, 3, 5, 10, 12, 14, 16, 19, 21].map(offset => entry + BigInt(offset));
  pcs.push(symbols.get('normal'), symbols.get('early'));
  assert.equal(pcs[7], symbols.get('tail'));
  await checkCuts(regions[0], pcs, 9, step);
});

test('a register diamond prepays full laps and refunds a shorter arm exactly', async t => {
  for (const pad of [false, true]) {
    const {regions, symbols, retired} = await capture(t, arms + (pad ? '; nop' : ''));
    assert.equal(retired, pad ? 600016n : 550016n);
    assert.equal(regions.length, 1);
    const {operations, tables} = instructions(regions[0]);
    const tail = pad ? 6 : 5;
    assert.deepEqual(tables, [tail + 2]);
    assert.equal(operations.filter(i => i.op === 0x6e).length, 1, 'one whole-lap quotient');

    const entry = symbols.get('loop');
    const pcs = [0, 5, 7, 9, 11].map(offset => entry + BigInt(offset));
    if (pad) pcs.push(entry + 14n);
    pcs.push(symbols.get('tail'), symbols.get('tail') + 2n, symbols.get('normal'));
    await checkCuts(regions[0], pcs, tail + 2, s => {
      const zero = (s.flags & 64n) !== 0n;
      s.last = s.op;
      switch (s.op++) {
        case 0: alu(s, 'test', s.r[0], 1n); break;
        case 1: if (zero) s.op = 4; break;
        case 2: s.r[0] = alu(s, 'add', s.r[0], s.r[3]); break;
        case 3: s.op = tail; break;
        case 4: s.r[0] = alu(s, 'add', s.r[0], 1n); break;
        case tail: s.r[1] = alu(s, 'dec', s.r[1], 1n); break;
        case tail + 1: if (!zero) s.op = 0; break;
        default: assert.ok(pad && s.last === 5); // NOP
      }
    });
  }
});

test('a guarded exit stops at the first true comparison, including a narrow counter and a bypass', async t => {
  // The checked entry already covers the long countdown and its early exit.
  const result = await capture(t, head + '; add %ebx,%eax');
  assert.equal(result.retired, 500003n);
  assert.equal(result.entryRetired, 99997n * 5n + 2n);
  assert.equal(result.regions.length, 0);
  for (const [body, retired] of [
    ['cmp $99999,%ecx; je early; add %ebx,%eax', 23n],
    ['test $1,%eax; jz choose; cmp $3,%ecx; choose: je early; add %ebx,%eax', 26n],
    ['cmp $4,%ebx; je early; add %ebx,%eax', 500016n],
  ]) {
    const run = await capture(t, body);
    assert.equal(run.retired, retired, body);
    assert.equal(run.regions.length, 0, body);
  }
  // A 16-bit guard sees 3 at 65539. The generated body must take that
  // first exit even though the 32-bit countdown still has work left.
  const narrow = await capture(t, 'cmp $3,%cx; je early; add %ebx,%eax');
  assert.equal(narrow.retired, (100000n - 65539n) * 5n + 18n);
  assert.equal(narrow.entryRetired, 0n);
  assert.equal(narrow.regions.length, 1);
  assert.deepEqual(instructions(narrow.regions[0]).tables, [5]);
});
