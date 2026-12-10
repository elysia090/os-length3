// This calls the actual opt-in protected executor on assembled x86 encodings.
// No toy CPU or WAT substitutes for a reached operation/physical-RAM store.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';

const module = new WebAssembly.Module(readFileSync(process.env.MACHINE_WASM));
const Status = Object.freeze({ off: 0, budget: 1, offer: 2, fence: 3, clock: 4, stop: 5, waiting: 6 });
const start = 0x100;
const maxClock = 0xffff_ffff_ffff_ffffn;
function newMachine(bytes, {entry = start, bind = true} = {}) {
  const e = new WebAssembly.Instance(module).exports;
  assert.equal(e.initPhysical(1, 39), 1);
  const p = e.seedRange(BigInt(entry), bytes.length);
  assert.notEqual(p, 0);
  const view = new Uint8Array(e.memory.buffer, p, bytes.length);
  view.set(bytes);
  assert.equal(e.boot32(BigInt(entry), 37), 1);
  if (bind) assert.equal(e.bindUnitTable(e.__indirect_function_table.grow(e.unitCapacity())), 1);
  return {e, view};
}
function enabled(bytes, now = 0n, entry = start) {
  const {e} = newMachine(bytes, {entry});
  assert.equal(e.irqBoundaryEnable(now), 1);
  assert.equal(e.irqBoundaryEnable(now), 0);
  return e;
}
const fields = e => Array.from({length: 6}, (_, i) => e.irqBoundaryField(i));
const cpu = e => ({
  gpr: Array.from({length: 16}, (_, i) => e.readGpr(i)), pc: e.readRip(), flags: e.readFlags(),
  retired: e.instructionsRetired(), decoded: e.instructionsDecoded(), reason: e.cpuStatus(),
  vector: e.cpuVector(), error: e.cpuError(), stack: e.segmentValue(2, 1), idt: e.tableValue(1, 0),
  ram: Array.from({length: 4096}, (_, i) => e.getPhysical8(BigInt(i))),
});
const dispatch = (e, grant, status) => assert.equal(e.irqBoundaryDrive(grant), status);

test('opt-in and raw existing lifecycle are separate; zero-import, no real clock or devices', () => {
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  const {e} = newMachine([0x90, 0xf4], {bind: false});
  assert.equal(e.irqBoundaryEnable(29n), 0);
  assert.equal(e.irqBoundaryArm(0n), 0n);
  assert.equal(e.irqBoundaryPoll(), Status.off);
  assert.equal(e.bindUnitTable(e.__indirect_function_table.grow(e.unitCapacity())), 1);
  assert.equal(e.enableLegacyClock(), 0);
  assert.equal(e.enableUart(), 0);
  assert.equal(e.enablePageSource(0, 1), 0);
  assert.equal(typeof e.deliverLinuxFault, 'undefined');
  const rawStarted = cpu(e);
  assert.equal(e.irqBoundaryEnable(29n), 1);
  assert.equal(e.dispatchUnits(5), 0); // not a path around an opted-in clock
  e.requestWindow(1); // the old observer is not the new token source
  assert.deepEqual(cpu(e), rawStarted);
  assert.equal(e.irqBoundaryLeave(), 1);
  assert.equal(e.dispatchUnits(1), 1);
  assert.equal(e.irqBoundaryEnable(30n), 0);
  assert.equal(e.dispatchUnits(1), 1);
  assert.equal(e.cpuStatus(), 1);
});

test('first reachable real boundary, once only, with exact register/RAM checkpoint', () => {
  // STI ; mov eax, 0x11223344 ; mov [0x3f0],eax ; HLT
  const instructions = [0xfb, 0xb8, 0x44, 0x33, 0x22, 0x11, 0xa3, 0xf0, 0x03, 0, 0, 0xf4];
  const e = enabled(instructions);
  const oracle = newMachine(instructions).e;
  assert.equal(e.irqBoundaryArm(0n), 1n);
  assert.equal(e.irqBoundaryLeave(), 0);
  assert.equal(e.irqBoundaryArm(1n), 0n);
  const b0 = [cpu(e), fields(e), e.dispatchCalls()];
  dispatch(e, 0, Status.budget);
  assert.deepEqual([cpu(e), fields(e), e.dispatchCalls()], b0);
  assert.equal(oracle.dispatchUnits(1), 1);
  dispatch(e, 1, Status.budget);
  assert.deepEqual(cpu(e), cpu(oracle));
  assert.deepEqual(fields(e), [1n, 1n, 1n, 0n, 2n, 1n]);
  assert.equal(e.irqBoundaryPoll(), Status.budget);
  assert.equal(e.irqBoundaryTake(), 0n);
  assert.equal(oracle.dispatchUnits(1), 1);
  dispatch(e, 1, Status.offer); // equal to the grant boundary; no following store
  assert.deepEqual(cpu(e), cpu(oracle));
  assert.deepEqual(fields(e), [2n, 1n, 1n, 1n, 3n, 0n]);
  dispatch(e, 12, Status.waiting);
  assert.equal(e.irqBoundaryPoll(), Status.waiting);
  assert.equal(e.irqBoundaryArm(2n), 0n);
  assert.equal(e.irqBoundaryLeave(), 0);
  assert.deepEqual(cpu(e), cpu(oracle));
  assert.equal(e.irqBoundaryTake(), 1n);
  assert.equal(e.irqBoundaryTake(), 0n);
  assert.equal(oracle.dispatchUnits(1), 1);
  dispatch(e, 24, Status.fence); // HLT still belongs to the precise path
  assert.deepEqual(cpu(e), cpu(oracle));
  assert.deepEqual(fields(e), [3n, 1n, 1n, 1n, 0n, 0n]);
  assert.deepEqual([0x3f0, 0x3f1, 0x3f2, 0x3f3].map(a => e.getPhysical8(BigInt(a))), [0x44, 0x33, 0x22, 0x11]);
  assert.equal(e.irqBoundaryLeave(), 1);
  assert.equal(e.dispatchUnits(9), 1);
  assert.equal(oracle.dispatchUnits(9), 1);
  assert.deepEqual(cpu(e), cpu(oracle));
  assert.equal(e.cpuStatus(), 1);
});

test('real single-successor STI does not nest, and CLI masks a pending event', () => {
  const variants = [
    {bytes: [0xfb, 0xfb, 0x90, 0xf4], at: 2},
    {bytes: [0xfb, 0xfa, 0x90, 0xfb, 0x90, 0xf4], at: 5},
  ];
  for (const {bytes, at} of variants) {
    const e = enabled(bytes), oracle = newMachine(bytes).e;
    assert.equal(e.irqBoundaryArm(0n), 1n);
    dispatch(e, 63, Status.offer);
    assert.equal(oracle.dispatchUnits(at), at);
    assert.deepEqual(cpu(e), cpu(oracle));
    assert.equal(e.readRip(), BigInt(start + at));
    assert.equal(e.irqBoundaryTake(), 1n);
  }
});

test('same full gate shape disagrees after due at 3, across every split of the actual prefix', () => {
  const fixtures = [
    {bytes: [0xfb, 0x90, 0xfa, 0xfb, 0x90, 0x90, 0xf4], at: 5},
    {bytes: [0xfb, 0x90, 0xfa, 0x90, 0xfb, 0x90, 0xf4], at: 6},
  ];
  for (const {bytes, at} of fixtures) for (let first = 0; first <= 7; ++first) {
    const e = enabled(bytes), oracle = newMachine(bytes).e;
    assert.notEqual(e.irqBoundaryArm(3n), 0n);
    assert.equal(oracle.dispatchUnits(Math.min(first, at)), Math.min(first, at));
    dispatch(e, first, first < at ? Status.budget : Status.offer);
    assert.deepEqual(cpu(e), cpu(oracle));
    if (first < at) {
      assert.equal(oracle.dispatchUnits(at - first), at - first);
      dispatch(e, 32, Status.offer);
      assert.deepEqual(cpu(e), cpu(oracle));
    }
    assert.equal(e.irqBoundaryField(0), BigInt(at));
    assert.equal(e.irqBoundaryTake(), 1n);
    assert.equal(e.irqBoundaryTake(), 0n);
  }
});

test('poll can notify a due token without executing, whereas raw zero is unchanged', () => {
  const e = enabled([0xfb, 0x90, 0xf4]);
  dispatch(e, 2, Status.budget);
  assert.equal(e.irqBoundaryArm(2n), 1n);
  const progress = [cpu(e), fields(e), e.dispatchCalls()];
  dispatch(e, 0, Status.budget);
  assert.deepEqual([cpu(e), fields(e), e.dispatchCalls()], progress);
  assert.equal(e.irqBoundaryPoll(), Status.offer);
  assert.equal(e.dispatchCalls(), progress[2]);
  assert.deepEqual(cpu(e), progress[0]);
  assert.equal(e.irqBoundaryTake(), 1n);
  assert.equal(e.irqBoundaryTake(), 0n);
  assert.equal(e.irqBoundaryArm(1n), 2n);
  assert.equal(e.irqBoundaryPoll(), Status.offer);
  assert.equal(e.irqBoundaryTake(), 2n);
  assert.equal(e.irqBoundaryPoll(), Status.budget);
});

test('ordinary bus failure never charges virtual time or retires, with prefix bytes surviving', () => {
  // mov eax,0xab ; store [0x3f0] ; STI ; store crossing the last physical byte
  const bytes = [0xb8, 0xab, 0, 0, 0, 0xa3, 0xf0, 3, 0, 0, 0xfb, 0xa3, 0xfd, 0x0f, 0, 0, 0xf4];
  for (const [due, phase] of [[3n, 2n], [4n, 1n]]) {
    const e = enabled(bytes), scalar = newMachine(bytes).e;
    assert.equal(e.irqBoundaryArm(due), 1n);
    assert.equal(scalar.dispatchUnits(32), 4);
    dispatch(e, 32, Status.stop);
    assert.deepEqual(cpu(e), cpu(scalar));
    assert.deepEqual(fields(e), [3n, 4n, 3n, 0n, phase, 1n]);
    assert.equal(e.readRip(), BigInt(start + 11));
    assert.equal(e.cpuStatus(), 4);
    assert.equal(e.getPhysical8(0x3f0n), 0xab);
    for (const p of [4093n, 4094n, 4095n]) assert.equal(e.getPhysical8(p), 0);
    const stopped = [cpu(e), fields(e), e.dispatchCalls()];
    assert.equal(e.irqBoundaryPoll(), Status.stop);
    dispatch(e, 0, Status.stop);
    assert.equal(e.irqBoundaryTake(), 0n);
    assert.equal(e.irqBoundaryLeave(), 0);
    assert.deepEqual([cpu(e), fields(e), e.dispatchCalls()], stopped);
  }
});

test('unknown and terminating operations have a precise fence; only the old path can execute them', () => {
  const variants = [
    [[0xc1, 0xc0, 1], 3, 0, 0], // legal but unsupported ROL
    [[0x0f, 0x0b], 2, 1, 6], // UD2
    [[0xeb, 0], 0, 1, 0], // branch, supported only in exact direct path
    [[0xf4], 1, 1, 0],
  ];
  for (const [suffix, oldStop, oldIssued, vector] of variants) {
    for (const due of [null, 2n]) {
      const e = enabled([0xfb, 0x90, ...suffix, 0xf4]);
      if (due !== null) assert.notEqual(e.irqBoundaryArm(due), 0n);
      dispatch(e, 7, due === null ? Status.fence : Status.offer);
      assert.equal(e.readRip(), 0x102n);
      assert.equal(e.instructionsRetired(), 2n);
      assert.equal(e.instructionsDecoded(), 2n);
      assert.equal(e.cpuStatus(), 0);
      if (due !== null) {
        assert.equal(e.irqBoundaryTake(), 1n);
        dispatch(e, 7, Status.fence);
        assert.equal(e.instructionsRetired(), 2n);
      }
      assert.equal(e.irqBoundaryLeave(), 1);
      assert.equal(e.dispatchUnits(1), oldIssued);
      assert.equal(e.cpuStatus(), oldStop);
      assert.equal(e.cpuVector(), vector);
    }
  }
  const fault = enabled([0xb8], 11n, 4095);
  dispatch(fault, 7, Status.stop);
  assert.equal(fault.cpuStatus(), 4);
  assert.deepEqual(fields(fault), [11n, 0n, 0n, 0n, 0n, 0n]);
});

test('clock exhaustion does not wrap, even on the same boundary as a due token', () => {
  for (const withToken of [false, true]) {
    const e = enabled([0xfb, 0xfb, 0x90, 0xf4], maxClock - 2n);
    if (withToken) assert.equal(e.irqBoundaryArm(maxClock), 1n);
    dispatch(e, 33, withToken ? Status.offer : Status.clock);
    assert.equal(e.readRip(), 0x102n);
    assert.equal(BigInt.asUintN(64, e.irqBoundaryField(0)), maxClock);
    assert.equal(e.instructionsRetired(), 2n);
    if (withToken) assert.equal(e.irqBoundaryTake(), 1n);
    dispatch(e, 3, Status.clock);
    assert.equal(e.readRip(), 0x102n);
    assert.equal(e.instructionsDecoded(), 2n);
    assert.equal(e.instructionsRetired(), 2n);
    assert.equal(BigInt.asUintN(64, e.irqBoundaryField(0)), maxClock);
  }
});

test('scalar preview still observes actual code bytes; no unchecked cached prefix', () => {
  const {e, view} = newMachine([0xfb, 0xb8, 37, 0, 0, 0, 0xf4]);
  assert.equal(e.irqBoundaryEnable(0n), 1);
  assert.equal(e.irqBoundaryArm(1n), 1n);
  dispatch(e, 1, Status.budget);
  view[2] = 73; // trusted raw embedding can retain its setup memory view
  dispatch(e, 31, Status.offer);
  assert.equal(e.readRip(), 0x106n);
  assert.equal(e.readGpr(0), 73n);
  assert.equal(e.irqBoundaryField(0), 2n);
  assert.equal(e.irqBoundaryTake(), 1n);
});
