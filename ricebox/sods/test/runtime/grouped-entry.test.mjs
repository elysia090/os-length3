import assert from 'node:assert/strict';
import {test} from 'node:test';
import {open, openDirect, openFixed, run} from '../../src/index.mjs';
import {assemble, module} from './support.mjs';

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

function entries(buffer) {
  const word = at => buffer.getUint32(at, true);
  assert.equal(word(4), 0, 'owner records stay in Wasm');
  assert.equal(word(8), 0, 'no portable relocations in an owned packet');
  assert.equal(word(12), 0, 'peer code is not duplicated');
  const physical = word(0);
  const peer = Buffer.from(new Uint8Array(buffer.buffer, buffer.byteOffset + 16, buffer.byteLength - 16));
  assert.equal(peer.length > 0, physical > 0);
  return {physical, peer};
}

async function observed(launch, fixture, grant, {retry = false} = {}) {
  const Native = WebAssembly.Instance;
  let packet, cut, planned, attached, retried = false;
  let binding = false, bindBytes = 0, bindInputs = 0;
  const output = [];
  const work = e => Array.from({length:7}, (_, i) => e.sods_entry_work(i) >>> 0);
  WebAssembly.Instance = new Proxy(Native, {construct(target, args) {
    const instance = Reflect.construct(target, args);
    const e = instance.exports;
    if (!e.sods_prepare_direct_v1) return instance;
    return {exports:{...e,
      sods_input(length) {
        if (binding) {
          bindBytes += length;
          bindInputs++;
        }
        return e.sods_input(length);
      },
      sods_entry_packet(which) {
        const size = e.sods_entry_packet(which) >>> 0;
        if (which === 1 && size) {
          const at = e.sods_entry_packet(0) >>> 0;
          const view = new DataView(e.memory.buffer, at, size);
          packet = entries(view);
          planned = work(e);
        }
        if (which === 2) binding = true;
        return size;
      },
      sods_entry_bind(first) {
        binding = false;
        if (retry) {
          // An unrepresentable table range must not clear the pending entry.
          assert.equal(e.sods_entry_bind(0xffffffff), 0);
          retried = true;
        }
        const result = e.sods_entry_bind(first);
        assert.equal(result, 1);
        attached = work(e);
        return result;
      },
      sods_entry_work(i) {
        return i === 0 && grant !== undefined ? grant : e.sods_entry_work(i);
      },
      sods_run_snapshot(budget, cooperative, writer) {
        const stop = e.sods_run_snapshot(budget, cooperative, writer);
        cut ??= {budget, stop, pc:e.sods_pc(), retired:e.sods_work(0), units:e.sods_work(10),
          flags:e.sods_flags(), fault:e.sods_fault_address(),
          entries:e.sods_work(34), entryRetired:e.sods_work(35), dynamic:e.sods_work(9),
          gpr:Array.from({length:16}, (_, i) => e.sods_register(i))};
        return stop;
      },
    }};
  }});
  try {
    const exit = await launch(fixture.bytes, (fd, bytes) => {
      assert.equal(fd, 1);
      output.push(Buffer.from(bytes));
      return bytes.length;
    }, {argv:['guest'], env:[], randomBytes:new Uint8Array(16)});
    assert.equal(exit, 37);
    assert.deepEqual(Buffer.concat(output), fixture.native.stdout);
    assert.ok(packet && cut);
    assert.equal(retried, retry);
    assert.equal(bindBytes, 0);
    assert.equal(bindInputs, 0);
    assert.deepEqual(attached, planned);
    return {packet, cut, planned, attached};
  } finally {
    WebAssembly.Instance = Native;
  }
}

test('Owned entry peers bind across the ULEB function-count boundary', async () => {
  const launch = await openDirect(module);
  for (const count of [127, 128]) {
    // The initial jump and the four register writes set up one Linux write.
    const fixture = await assemble([
      'jmp start', '.balign 64', 'start:',
      `.rept ${count - 5}`, 'mov $78,%r11', '.endr',
      'mov $1,%eax', 'mov $1,%edi', 'mov %rsp,%rsi', 'mov $1,%edx', 'syscall',
      'mov $60,%eax', 'mov $37,%edi', 'syscall',
    ].join('\n'));
    assert.equal(fixture.native.status, 37);
    const owned = await observed(launch, fixture, count);
    assert.equal(owned.packet.physical, count);
    assert.equal(owned.cut.retired, BigInt(count));
  }
});

test('Direct groups live arithmetic and resumes at every checked budget cut', async () => {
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
  ]) {
    const retry = grant === 1;
    const {cut} = await observed(launch, fixture, grant, {retry});
    assert.equal(cut.entryRetired, BigInt(grant));
    assert.equal(cut.dynamic, 0n);
    assert.equal(cut.budget, grant);
    assert.equal(cut.stop, 0);
    assert.equal(cut.retired, BigInt(grant));
    assert.equal(cut.pc, fixture.symbols.get(label));
    assert.equal(cut.gpr[12], result);
    assert.equal(cut.flags & 0x8d5n, flags);
  }
});

test('a reachable side entrance ends the Direct arithmetic group', async () => {
  const fixture = await assemble([
    'jmp init', '.balign 32', 'init:', 'xor %r12d,%r12d',
    'test %r12d,%r12d', 'jne join', 'add $4,%r12d',
    'join:', 'cmp $4,%r12d', 'joined:', writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  for (const [grant, label] of [[5, 'join'], [6, 'joined']]) {
    const {cut, packet} = await observed(launch, fixture, grant);
    assert.ok(packet.physical > 0);
    assert.equal(cut.stop, 0);
    assert.equal(cut.pc, fixture.symbols.get(label));
    assert.equal(cut.gpr[12], 4n);
    assert.equal(cut.entryRetired, BigInt(grant));
    assert.equal(cut.dynamic, 0n);
  }
});

test('Direct keeps owner-local exits when the peer has no functions', async () => {
  const fixture = await assemble([
    'cmc', 'xor %r12d,%r12d', 'cmp $0,%r12d', writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  const owned = await observed(launch, fixture, 1);
  assert.equal(owned.packet.physical, 0);
  assert.equal(owned.packet.peer.length, 0);
});

test('Direct retires the actual indirect register cycle through the terminal JZ in one grant', async () => {
  const length = 4080, laps = 4096;
  const fixture = await assemble([
    'jmp init', '.balign 32', 'init:', `mov $${laps},%r11d`, 'xor %r12d,%r12d',
    'lea head(%rip),%r10', 'head:', `.rept ${length}`, 'add $1,%r12d', '.endr',
    'dec %r11d', 'jz end', 'jmp *%r10', 'end:', `cmp $${length * laps},%r12d`, writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  const grant = 4 + laps * (length + 3) - 1;
  const owned = await observed(launch, fixture, grant);
  const {cut} = owned;
  // Setup (4), latch (3), comparison/branch (2), and both outgoing
  // arms to their syscalls (6 and 3).
  const other = 4 + 3 + 2 + 6 + 3;
  assert.equal(owned.planned[0], length + other);
  assert.equal(owned.attached[0], length + other);
  assert.equal(cut.stop, 0);
  assert.equal(cut.pc, fixture.symbols.get('end'));
  assert.equal(cut.units, BigInt(grant));
  assert.equal(cut.retired, cut.units);
  assert.equal(cut.entryRetired, cut.units);
  assert.equal(cut.dynamic, 0n);
  assert.equal(cut.entries, 2n); // setup, then the complete register cycle
  assert.equal(cut.gpr[11], 0n);
  assert.equal(cut.gpr[12], BigInt(length * laps));
  assert.equal(cut.flags & 0x8d5n, 0x44n);
});

test('Direct preserves Linux flags for mixed, self and partial-width arithmetic at every cut', async () => {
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
      const {cut} = await observed(launch, fixture, grant);
      assert.equal(cut.stop, 0);
      assert.equal(cut.retired, BigInt(grant));
      assert.equal(cut.units, cut.retired);
      assert.equal(cut.dynamic, 0n);
      assert.equal(cut.entryRetired, cut.retired);
    }
  }
});

test('owner-only countdown packets cannot become another launch’s binding or survive staging', async () => {
  const fixture = await assemble([
    'xor %r12d,%r12d', 'mov $23,%ecx',
    'again: add $7,%r12', 'dec %ecx', 'jnz again',
    'cmp $161,%r12', writeAndExit,
  ].join('\n'), true);
  assert.equal(fixture.native.status, 37);

  function prepare(bias) {
    const e = new WebAssembly.Instance(module, {io:{write:() => assert.fail()}}).exports;
    const elf = fixture.bytes;
    assert.equal(e.sods_source_begin(BigInt(elf.length), bias, 1), 1);
    for (let size; (size = e.sods_source_length() >>> 0);) {
      const at = Number(e.sods_source_offset()), p = e.sods_source_pointer() >>> 0;
      assert.ok(p && at >= 0 && at + size <= elf.length);
      new Uint8Array(e.memory.buffer, p, size).set(elf.subarray(at, at + size));
      assert.notEqual(e.sods_source_commit(), 0);
    }
    const p = e.sods_input(4) >>> 0;
    new Uint8Array(e.memory.buffer, p, 4).fill(0);
    assert.equal(e.sods_prepare_direct_v1(bias, 1), 1);
    const size = e.sods_entry_packet(1) >>> 0;
    const packet = new Uint8Array(e.memory.buffer, e.sods_entry_packet(0) >>> 0, size).slice();
    e.sods_entry_packet(2);
    const {physical, peer} = entries(new DataView(packet.buffer));
    assert.ok(physical > 0);
    const table = e.__indirect_function_table;
    table.grow(7);
    const base = table.grow(physical);
    new WebAssembly.Instance(new WebAssembly.Module(peer), {entry:{
      read:e.sods_region_read, memory:e.memory, table, base,
    }});
    return {e, packet, base};
  }
  const biases = [0x100400000n, 0x700400000n];
  const a = prepare(biases[0]), b = prepare(biases[1]);
  assert.notDeepEqual(a.packet, b.packet);
  const p = b.e.sods_input(a.packet.length) >>> 0;
  new Uint8Array(b.e.memory.buffer, p, a.packet.length).set(a.packet);
  assert.equal(b.e.sods_entry_bind(b.base), 0);
  assert.equal(b.e.sods_entry_bind(b.base), 1);
  assert.equal(b.e.sods_entry_bind(b.base), 0);
  assert.equal(a.e.sods_stage_entry(), 1);
  assert.equal(a.e.sods_entry_bind(a.base), 0);

  const normal = await open(module), fixed = await openFixed(module), launch = await openDirect(module);
  for (const loadBias of biases) {
    const args = {loadBias, argv:['guest'], env:[], randomBytes:new Uint8Array(16)};
    const image = normal(fixture.bytes, args), compact = fixed(fixture.bytes, args);
    assert.deepEqual(image.bytes, compact.bytes);
    for (const route of [image.bytes, compact, launch]) {
      const chunks = [];
      const write = (fd, bytes) => {
        assert.equal(fd, 1);
        chunks.push(Buffer.from(bytes));
        return bytes.length;
      };
      const status = await (route === launch ? launch(fixture.bytes, write, args) : run(route, write, args));
      assert.equal(status, fixture.native.status);
      assert.deepEqual(Buffer.concat(chunks), fixture.native.stdout);
    }
  }
});
