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
  const physical = word(0);
  const recordsEnd = 16 + word(4);
  const starts = word(16);
  let at = 44 + 8 * word(40);
  let logical = 0;
  for (let i = 0; i < starts; i++) {
    logical += buffer.getUint8(at + 8);
    at += 13 + word(at + 9);
  }
  assert.equal(at, recordsEnd);
  return {physical, logical};
}

async function observed(launch, fixture, grant, retry = false) {
  const Native = WebAssembly.Instance;
  let packet, cut, originalRecords, retried = false;
  const output = [];
  WebAssembly.Instance = new Proxy(Native, {construct(target, args) {
    const instance = Reflect.construct(target, args);
    const e = instance.exports;
    if (!e.sods_prepare_direct) return instance;
    return {exports:{...e,
      sods_entry_packet(which) {
        const size = e.sods_entry_packet(which) >>> 0;
        if (which === 1 && size) {
          const at = e.sods_entry_packet(0) >>> 0;
          const view = new DataView(e.memory.buffer, at, size);
          packet = entries(view);
          if (retry) {
            originalRecords = new Uint8Array(e.memory.buffer, at + 16, view.getUint32(4, true)).slice();
          }
        }
        return size;
      },
      sods_entry_bind(first) {
        if (retry) {
          assert.ok(originalRecords?.length);
          // An unrepresentable table range rejects this attempt, not the
          // still-uninstalled owner record. Retry with the original input.
          assert.equal(e.sods_entry_bind(0xffffffff), 0);
          const at = e.sods_input(originalRecords.length) >>> 0;
          assert.notEqual(at, 0);
          new Uint8Array(e.memory.buffer, at, originalRecords.length).set(originalRecords);
          retried = true;
        }
        return e.sods_entry_bind(first);
      },
      sods_entry_work(i) {
        return i === 0 && grant !== undefined ? grant : e.sods_entry_work(i);
      },
      sods_run_snapshot(budget, cooperative, writer) {
        const stop = e.sods_run_snapshot(budget, cooperative, writer);
        cut ??= {budget, stop, pc:e.sods_pc(), retired:e.sods_work(0), flags:e.sods_flags(),
          result:e.sods_register(12)};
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
    return {packet, cut};
  } finally {
    WebAssembly.Instance = Native;
  }
}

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
    const {packet, cut} = await observed(launch, fixture, grant, grant === 1);
    // Seven logical instructions have two generated functions.
    assert.equal(packet.logical - packet.physical, 7 - 2);
    assert.equal(cut.budget, grant);
    assert.equal(cut.stop, 0);
    assert.equal(cut.retired, BigInt(grant));
    assert.equal(cut.pc, fixture.symbols.get(label));
    assert.equal(cut.result, result);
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
  const {packet} = await observed(await openDirect(module), fixture);
  assert.equal(packet.logical, packet.physical);
});
