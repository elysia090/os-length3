import assert from 'node:assert/strict';
import test from 'node:test';
import {authoredPlan, stagedPlan} from '../plan.ts';

const pin = 'a'.repeat(64);
const geometry = {cols: 83, rows: 29};

test('a system declaration does not accept legacy authority or imaginary argv', () => {
  const guest = {profile: 'linux-system-v2', directory: './capsule', releaseSha256: pin};
  assert.deepEqual(authoredPlan({guest, terminal: geometry}), {
    mode: 'system', guest: {directory: './capsule', releaseSha256: pin},
    terminal: {...geometry, autoStart: true},
  });
  assert.throws(() => authoredPlan({guest, terminal: {...geometry, argv: ['/bin/sh']}}), /system terminal/);
  assert.throws(() => authoredPlan({guest: {...guest, webrootSha256: pin}}), /system guest/);
  assert.throws(() => authoredPlan({guest: {...guest, profile: 'linux-system-v1'}}), /exact profile/);
  const plan = {v: 2, terminal: geometry, releaseSha256: pin};
  assert.equal(stagedPlan(plan).v, 2);
  assert.throws(() => stagedPlan({...plan, activation: {sha256: pin}}), /staged system/);
  assert.throws(() => stagedPlan({...plan, releaseSha256: ''}), /system guest identity/);
});
test('a workspace-required system plan does not auto-start or inherit a package root', () => {
  const releaseSha256 = 'a'.repeat(64);
  const guest = {profile: 'linux-system-v2', releaseSha256, workspace: 'required'};
  assert.equal(authoredPlan({guest}).terminal.autoStart, false);
  assert.equal(stagedPlan({v: 2, releaseSha256, workspace: 'required', terminal: {}}).terminal.autoStart, false);
  assert.throws(() => authoredPlan({guest, terminal: {autoStart: true}}), /explicit launch/);
  assert.throws(() => stagedPlan({v: 2, releaseSha256, workspace: 'ambient', terminal: {}}), /workspace policy/);
});
