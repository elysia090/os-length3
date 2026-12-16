import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/index.mjs';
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
  const physical = word(0), records = word(4);
  const recordsEnd = 16 + records;
  const rawEnd = recordsEnd + 4 * word(8) + word(12);
  const copy = (a, b) => Buffer.from(new Uint8Array(buffer.buffer, buffer.byteOffset + a, b - a));
  const generated = [];
  if (records !== 0) {
    const starts = word(16);
    let at = 44 + 8 * word(40);
    for (let i = 0; i < starts; i++) {
      if (buffer.getUint8(at + 8)) generated.push(buffer.getBigUint64(at, true));
      at += 13 + word(at + 9);
    }
    assert.equal(at, recordsEnd);
    assert.equal(generated.length, physical);
  }
  return {physical, generated, records, vertices: records ? word(16) : 0, raw:copy(recordsEnd, rawEnd),
    peer:copy(rawEnd, buffer.byteLength)};
}

async function observed(launch, fixture, grant, {owned = true, retry = false} = {}) {
  const Native = WebAssembly.Instance;
  let packet, cut, originalRecords, planned, attached, retried = false;
  let binding = false, bindBytes = 0, bindInputs = 0;
  const output = [];
  const work = e => Array.from({length:7}, (_, i) => e.sods_entry_work(i) >>> 0);
  WebAssembly.Instance = new Proxy(Native, {construct(target, args) {
    const instance = Reflect.construct(target, args);
    const e = instance.exports;
    if (!e.sods_prepare_direct) return instance;
    return {exports:{...e,
      sods_negotiate_direct_entry_v1: owned ? e.sods_negotiate_direct_entry_v1 : undefined,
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
          if (retry && !owned) {
            originalRecords = new Uint8Array(e.memory.buffer, at + 16, view.getUint32(4, true)).slice();
          }
        }
        if (which === 2) binding = true;
        return size;
      },
      sods_entry_bind(first) {
        binding = false;
        if (retry) {
          // An unrepresentable table range rejects the attempt, not the
          // owner's pending entry. The legacy call consumes the input bytes.
          assert.equal(e.sods_entry_bind(0xffffffff), 0);
          if (!owned) {
            assert.ok(originalRecords?.length);
            const at = e.sods_input(originalRecords.length) >>> 0;
            assert.notEqual(at, 0);
            new Uint8Array(e.memory.buffer, at, originalRecords.length).set(originalRecords);
          }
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
    return {packet, cut, planned, attached, bindBytes, bindInputs};
  } finally {
    WebAssembly.Instance = Native;
  }
}

function sameOwnerRecords(wire, owned) {
  assert.equal(owned.packet.records, 0);
  assert.equal(owned.bindBytes, 0);
  assert.equal(owned.bindInputs, 0);
  assert.ok(wire.packet.records > 0);
  assert.equal(wire.bindInputs, 1);
  assert.equal(wire.bindBytes, wire.packet.records);
  assert.equal(owned.packet.physical, wire.packet.physical);
  assert.deepEqual(owned.packet.raw, wire.packet.raw);
  assert.deepEqual(owned.packet.peer, wire.packet.peer);
  assert.deepEqual(owned.planned, wire.planned);
  assert.deepEqual(owned.attached, wire.attached);
  assert.deepEqual(owned.cut, wire.cut);
}

test('Entry packets keep relocations valid across the ULEB function-count boundary', async () => {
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
    const wire = await observed(launch, fixture, count, {owned:false});
    const owned = await observed(launch, fixture, count);
    sameOwnerRecords(wire, owned);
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
    const wire = await observed(launch, fixture, grant, {owned:false, retry});
    const owned = await observed(launch, fixture, grant, {retry});
    sameOwnerRecords(wire, owned);
    const {cut} = owned;
    const generated = wire.packet.generated;
    assert.ok(!generated.some(pc => fixture.symbols.get('init') <= pc && pc < fixture.symbols.get('after_compare')));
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
    'join:', 'cmp $4,%r12d', writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  const wire = await observed(launch, fixture, undefined, {owned:false});
  const owned = await observed(launch, fixture);
  sameOwnerRecords(wire, owned);
  assert.ok(wire.packet.generated.includes(fixture.symbols.get('join')));
});

test('Direct keeps owner-local exits when the peer has no functions', async () => {
  const fixture = await assemble([
    'cmc', 'xor %r12d,%r12d', 'cmp $0,%r12d', writeAndExit,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const launch = await openDirect(module);
  const wire = await observed(launch, fixture, 1, {owned:false});
  const owned = await observed(launch, fixture, 1);
  sameOwnerRecords(wire, owned);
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
  const wire = await observed(launch, fixture, grant, {owned:false});
  const owned = await observed(launch, fixture, grant);
  sameOwnerRecords(wire, owned);
  const {cut} = owned;
  // Setup (4), latch (3), comparison/branch (2), and both outgoing
  // arms to their syscalls (6 and 3). The body has one head per page.
  const other = 4 + 3 + 2 + 6 + 3;
  const pages = Math.ceil((Number(fixture.symbols.get('head') & 4095n) + 4 * length) / 4096);
  assert.equal(wire.packet.vertices, pages + other);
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
