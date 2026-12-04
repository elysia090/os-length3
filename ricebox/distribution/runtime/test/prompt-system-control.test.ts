import assert from 'node:assert/strict';
import test from 'node:test';
import {promptControl} from '../prompt-system-control.ts';
import {authoredPlan, stagedPlan} from '../../starter/plan.ts';

const frame = (type: number, identity = new Uint8Array(16), status = 0) =>
  Uint8Array.of(0x50, 0x52, 0x4d, 0x31, type, 0, status & 255, status >> 8, ...identity);
const session = Uint8Array.from({length: 16}, (_, i) => i + 1);
const geometry = {cols: 83, rows: 29};
const pin = 'a'.repeat(64);

function handshake(control: ReturnType<typeof promptControl>) {
  assert.equal(control.read(false), undefined);
  const hello = frame(1);
  for (const byte of hello) control.write(Uint8Array.of(byte));
  for (const byte of [...session, 83, 0, 29, 0]) {
    assert.equal(control.read(false), byte);
    assert.equal(control.read(false), byte);
    control.read(true);
  }
  assert.equal(control.read(false), undefined);
}

test('the control lane transports a one-use challenge, READY and raw wait status in order', () => {
  const events: unknown[] = [];
  const control = promptControl(geometry, event => events.push(event), session);
  handshake(control);
  control.write(frame(2, session));
  assert.deepEqual(events, [{type: 'ready'}]);
  control.write(frame(3, session, 37 << 8));
  control.finish();
  assert.deepEqual(events, [{type: 'ready'}, {type: 'exit', status: 37 << 8}]);
  assert.throws(() => control.write(frame(3, session, 37 << 8)), /closed/);
  assert.throws(() => control.finish(), /Incomplete/);
});

test('wrong session, stale ordering, reserved frame bytes, and early close fail closed', () => {
  const newControl = () => promptControl(geometry, () => assert.fail('Unexpected event'), session);
  const wrong = newControl();
  handshake(wrong);
  assert.throws(() => wrong.write(frame(2, new Uint8Array(16).fill(255))), /Wrong.*session/);
  const early = newControl();
  early.write(frame(1));
  assert.throws(() => early.write(frame(2, session)), /Wrong.*session/);
  const stop = newControl();
  handshake(stop);
  assert.throws(() => stop.write(frame(3, session)), /Expected.*READY/);
  const malformed = newControl();
  const bad = frame(1);
  bad[5] = 1;
  assert.throws(() => malformed.write(bad), /Malformed/);
  const cut = newControl();
  cut.write(frame(1).slice(0, 22));
  assert.throws(() => cut.finish(), /Incomplete/);
  const invalidExit = promptControl(geometry, () => {}, session);
  handshake(invalidExit);
  invalidExit.write(frame(2, session));
  assert.throws(() => invalidExit.write(frame(3, session, 0x137f)), /wait status/);
});

test('a system declaration does not accept legacy authority or imaginary argv', () => {
  const guest = {profile: 'linux-system-v1', directory: './capsule', releaseSha256: pin};
  assert.deepEqual(authoredPlan({guest, terminal: geometry}), {
    mode: 'system', guest: {directory: './capsule', releaseSha256: pin},
    terminal: {...geometry, autoStart: true},
  });
  assert.throws(() => authoredPlan({guest, terminal: {...geometry, argv: ['/bin/sh']}}), /system terminal/);
  assert.throws(() => authoredPlan({guest: {...guest, webrootSha256: pin}}), /system guest/);
  const plan = {v: 4, terminal: geometry, releaseSha256: pin};
  assert.equal(stagedPlan(plan).v, 4);
  assert.throws(() => stagedPlan({...plan, activation: {sha256: pin}}), /staged system/);
  assert.throws(() => stagedPlan({...plan, releaseSha256: ''}), /system guest identity/);
});
