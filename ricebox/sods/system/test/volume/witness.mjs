import {runLinux} from '../../index.mjs';

export const bytes = 16 * 1024 * 1024;

export async function witness(base, pin, phase, volume, stats, generation, log, fault) {
  if (!['write', 'read'].includes(phase) || volume.bytes !== bytes)
    throw new Error('Unrecognized storage fixture');
  const marker = phase === 'write' ? 'RICEBOX-DISK-COMMITTED' : 'RICEBOX-DISK-REOPENED';
  let line = '', seen = false, ext4 = false, block = false, outcome;
  const start = performance.now();
  const result = await runLinux(new URL(phase + '/release.json', base), pin, {
    disk: () => ({identity: [1n, 2n, 3n, 4n], generation, volume}),
    signal: AbortSignal.timeout(1200000),
    shouldClose: () => seen,
    onConsole(chunk) {
      for (const b of chunk) {
        if (b !== 10) {
          line = (line + String.fromCharCode(b)).slice(-512);
          continue;
        }
        const current = line.trimEnd(); line = '';
        log(current);
        if (current.startsWith('RICEBOX-DISK-FAIL')) {
          if (!fault?.failed || !/^RICEBOX-DISK-FAIL durable (file|directory) errno=5$/.test(current))
            throw new Error(current);
          outcome = current;
          seen = true;
        }
        if (/virtio_blk virtio\d+: \[vda\] 32768 512-byte logical blocks/.test(current)) block = true;
        if (/EXT4-fs \(vda\): mounted filesystem/.test(current)) {
          ext4 = true;
          if (fault) fault.armed = true;
        }
        if (current === marker) {
          if (fault) throw new Error('Guest falsely reported durability after failing flush');
          outcome = current;
          seen = true;
        }
      }
    },
  });
  if (!seen || !block || !ext4 || !stats.read ||
      (phase === 'write' && (!stats.write || !(fault ? fault.failed : stats.flush))))
    throw new Error('Incomplete block witness: ' + JSON.stringify(result.nextGate,
      (_, x) => typeof x === 'bigint' ? String(x) : x));
  return {phase, stats, marker: outcome, retired: String(result.retired),
    milliseconds: Math.round(performance.now() - start)};
}
