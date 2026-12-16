import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import {openDirect} from '../../src/index.mjs';
import {instantiate} from '../../src/engine.mjs';
import {assemble, guest, translator} from './native-oracle.mjs';
import {bootDirect} from './branch-dag/direct-owner.mjs';

const module = await WebAssembly.compile(translator);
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
  const Original = WebAssembly.Instance, linked = [];
  t.mock.method(WebAssembly, 'Instance', function(bytes, imports) {
    if (imports?.entry) linked.push(bytes);
    return new Original(bytes, imports);
  });
  const direct = await openDirect(module);
  const actual = [];
  assert.equal(await direct(demo.elf, (fd, bytes) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), 37);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.deepEqual(linked, []);
});

test('finite grants publish the same complete CPU state at every cut', () => {
  const collect = buf => (fd, bytes) => {buf.push([fd, Buffer.from(bytes)]);return bytes.length;};
  const output = [], reference = [];
  const direct = bootDirect(module, demo.elf, collect(output), true);
  direct.enableEntry();
  const raw = instantiate(module, collect(reference), {});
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
  const Original = WebAssembly.Instance;
  let root;
  t.mock.method(WebAssembly, 'Instance', function(bytes, imports) {
    const instance = new Original(bytes, imports);
    if (instance.exports.sods_prepare_direct) root = instance.exports;
    return instance;
  });
  const fixture = assemble(guest('nop; mov $37,%edi; mov $60,%eax; syscall'));
  const direct = bootDirect(module, fixture.elf, () => assert.fail('unexpected output'), true);
  direct.enableEntry();
  assert.equal(direct.run(1).code, 0);
  assert.equal(direct.entryWork().retired, 1n);
  const pc = direct.context().pc;
  const ptr = root.sods_program_address(pc, 5n, 1);
  assert.notEqual(ptr, -1);
  new Uint8Array(root.memory.buffer, ptr >>> 0, 5)[1] = 81;
  assert.equal(direct.run(3).exit, 81);
  assert.equal(direct.entryWork().retired, 1n);
});

test('the full repeated record is reused but RIP and budget cuts belong to each real start', () => {
  const fixture = assemble(guest(
    '.byte 0x48,0x8d,0x05,0,0,0,0; .byte 0x48,0x8d,0x05,0,0,0,0\n'
    +'add $1,%al; add $2,%al; mov $37,%edi; mov $60,%eax; syscall'
  ));
  const direct = bootDirect(module, fixture.elf, () => assert.fail('unexpected output'), true);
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
  const Original = WebAssembly.Instance, linked = [];
  t.mock.method(WebAssembly, 'Instance', function(bytes, imports) {
    if (imports?.entry) linked.push(bytes);
    return new Original(bytes, imports);
  });
  const direct = await openDirect(module), actual = [];
  assert.equal(await direct(fixture.elf, (fd, bytes) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), 37);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.equal(linked.length, 1);
});

test('a decoded straight prefix keeps both overlapping starts of its linked continuation', async t => {
  const fixture = assemble(guest(
    'mov $0,%ebx; add $1,%ebx; mov (%rsp),%edi; cmp $1,%edi; jne inner\n'
    +'whole: .byte 0xb8\ninner: .byte 0xb8,37,0,0,0x90\n'
    +'mov %eax,%edi; and $255,%edi; mov $60,%eax; syscall'
  ));
  const Original = WebAssembly.Instance;
  let owner;
  t.mock.method(WebAssembly, 'Instance', function(m, imports) {
    const instance = new Original(m, imports);
    if (instance.exports.sods_prepare_direct) owner=instance.exports;
    return instance;
  });
  const direct = await openDirect(module);
  for (const extras of [[], ['extra']]) {
    const linux = spawnSync(fixture.file, extras, {env:{}});
    assert.equal(linux.status, extras.length ? 37 : 184);
    assert.equal(await direct(fixture.elf, () => assert.fail('unexpected output'),
       {...options, argv: ['guest', ...extras]}), linux.status);
    assert.equal(owner.sods_work(20), 0n);
    assert.equal(owner.sods_work(34), 1n);
    assert.equal(owner.sods_work(0), owner.sods_work(35) + 1n);
  }
});

test('without negotiated resident entries the same Wasm exposes the older linked path', async t => {
  const Original = WebAssembly.Instance, linked = [];
  t.mock.method(WebAssembly, 'Instance', function(bytes, imports) {
    if (imports?.entry) linked.push(bytes);
    const result = new Original(bytes, imports);
    if (result.exports.sods_resident_entry_enable)
      return { exports: {...result.exports,
        sods_resident_entry_enable: undefined, sods_negotiate_direct_entry_v1: undefined} };
    return result;
  });
  const linux = spawnSync(demo.file, [], {env:{}});
  assert.equal(linux.status, 37);
  const direct = await openDirect(module), actual = [];
  assert.equal(await direct(demo.elf, (fd, bytes) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), 37);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.equal(linked.length, 1);
});

test('sequence runs preserve dependent carry, same-op widths and middle-grant register state', () => {
  const fixture = assemble(guest(
    'mov $0xfe,%eax; cmp $0xff,%al\n'
    +'.rept 387\nadc $1,%al\n.endr\n'
    +'.rept 17\nmov %ah,%al\n.endr\n'
    +'.rept 5\nlea 0(%rip),%rdi\n.endr\n'
    +'mov $37,%edi; mov $60,%eax; syscall'
  ));
  const direct = bootDirect(module, fixture.elf, () => assert.fail('unexpected output'), true);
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
  const direct = bootDirect(module, fixture.elf, noOutput, true);
  direct.enableEntry();
  const raw = instantiate(module, noOutput, {});
  raw.load(fixture.elf, {argv:['guest'], env:[], random:new Uint8Array(16)});
  assert.equal(direct.entryWork().starts, 2n);
  let stop;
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
  assert.equal(stop.exit, 37);
  assert.equal(direct.entryWork().retired, 22n);
});

test('mutation at a post-syscall run cut consumes only the newly authorized bytes', t => {
  const Original = WebAssembly.Instance;
  let owner;
  t.mock.method(WebAssembly, 'Instance', function(bytes, imports) {
    const instance = new Original(bytes, imports);
    if (instance.exports.sods_prepare_direct) owner = instance.exports;
    return instance;
  });
  const fixture = assemble(guest('mov $39,%eax; syscall; mov $0,%edi\n'
    +'.rept 12\ninc %edi\n.endr\nmov $60,%eax; syscall'));
  const direct = bootDirect(module, fixture.elf, () => assert.fail('unexpected output'), true);
  direct.enableEntry();
  assert.equal(direct.run(2).code, 0);
  assert.equal(direct.run(3).code, 0);
  assert.equal(direct.context().gpr[7], 2n);
  assert.equal(direct.entryWork().retired, 4n);
  const ptr = owner.sods_program_address(direct.context().pc, 2n, 1);
  assert.notEqual(ptr, -1);
  const bytes = new Uint8Array(owner.memory.buffer, ptr >>> 0, 2);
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
  const Original = WebAssembly.Instance, linked = [];
  let owner;
  t.mock.method(WebAssembly, 'Instance', function(m, imports) {
    if (imports?.entry) linked.push(m);
    const instance = new Original(m, imports);
    if (instance.exports.sods_prepare_direct) owner = instance.exports;
    return instance;
  });
  const direct = await openDirect(module), actual = [];
  assert.equal(await direct(fixture.elf, (fd, bytes) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), 37);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.deepEqual(linked, []);
  // Neither stack operation retires in the entry path. Both register
  // spans surrounding them and the post-write repetition use that path.
  assert.equal(owner.sods_work(35), 3078n);
  assert.equal(owner.sods_work(0), 3082n);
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
  const Original = WebAssembly.Instance, linked = [];
  let owner;
  t.mock.method(WebAssembly, 'Instance', function(m, imports) {
    if (imports?.entry) linked.push(m);
    const instance = new Original(m, imports);
    if (instance.exports.sods_prepare_direct) owner = instance.exports;
    return instance;
  });
  const launch = await openDirect(module), actual = [];
  assert.equal(await launch(fixture.elf, (fd, bytes) => {
    assert.equal(fd, 1);
    actual.push(Buffer.from(bytes));
    return bytes.length;
  }, options), linux.status);
  assert.deepEqual(Buffer.concat(actual), linux.stdout);
  assert.deepEqual(linked, []);
  assert.equal(owner.sods_work(35), 3080n);
  assert.equal(owner.sods_work(0), 3085n);
});

test('an ordinary inaccessible load stops the corridor before later register effects', () => {
  const fixture = assemble(guest(
    'mov $37,%eax; mov $0x506000,%edi; mov (%rdi),%r8; '
    +'mov %eax,%edi; mov $60,%eax; syscall'
  ));
  const linux = spawnSync(fixture.file, [], {env:{}});
  assert.equal(linux.signal, 'SIGSEGV');
  const noOutput = () => assert.fail('unexpected output');
  const direct = bootDirect(module, fixture.elf, noOutput, true);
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

test('a certified private write still returns the real Linux EFAULT before exit', async t => {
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
  const Original = WebAssembly.Instance;
  let older, called, first, last;
  t.mock.method(WebAssembly, 'Instance', function(m, imports) {
    const instance = new Original(m, imports);
    const e = instance.exports;
    if (!e.sods_prepare_direct) return instance;
    return { exports: {
      ...e,
      ...(older ? {sods_private_recipe_retention: undefined} : {}),
      sods_run_snapshot(...args) {
        const stop = e.sods_run_snapshot(...args);
        if (called) {
          last = { starts: e.sods_work(27), graph: e.sods_work(11), retired: e.sods_work(0) };
          first ??= last;
        }
        return stop;
      },
    }};
  });
  const launch = await openDirect(module);
  let exactRetired;
  for (older of [false, true]) {
    called = false;
    first = undefined;
    const bytes = [];
    assert.equal(await launch(demo.elf, (fd, out) => {
      assert.equal(fd, 1); called = true;
      bytes.push(Buffer.from(out)); return out.length;
    }, options), linux.status);
    assert.deepEqual(Buffer.concat(bytes), linux.stdout);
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
  const Original = WebAssembly.Instance;
  let older, owner;
  t.mock.method(WebAssembly, 'Instance', function(m, imports) {
    const instance = new Original(m, imports);
    if (!instance.exports.sods_prepare_direct) return instance;
    owner = instance.exports;
    return older ? { exports: {...owner, sods_private_recipe_retention: undefined} } : instance;
  });
  const run = await openDirect(module);
  let exact;
  for (older of [false, true]) {
    const offered = [];
    assert.equal(await run(fixture.elf, (fd, b) => {
      assert.equal(fd, 1);
      offered.push(Buffer.from(b));
      return 1;
    }, options), 37);
    assert.deepEqual(offered, [Buffer.from('abc')]);
    const retirement = [owner.sods_work(0), owner.sods_work(10)];
    exact ??= retirement;
    assert.deepEqual(retirement, exact);
  }
});

test('a grant ending exactly before the certified syscall does not write early', () => {
  const actual = [], expected = [];
  const receive = out => (fd, b) => {out.push([fd, Buffer.from(b)]); return b.length;};
  const direct = bootDirect(module, demo.elf, receive(actual), true);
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
