import {runLinux} from '../linux.mjs';

export const pin = '7ae8a85018b49656c8212e4984baf9500656ee3a2ef642a149752954924729f9';

export async function witness(base, report = () => {}) {
  const tests = [];
  for (const [variant, expected] of [
    ['good', 'Sods release identity mismatch'],
    ['missing', 'Exact Sods extent unavailable: kernel'],
    ['corrupt', 'Sods extent identity mismatch: kernel'],
  ]) {
    let output = 0;
    try {
      await runLinux(new URL(variant + '/release.json', base), variant === 'good' ? '0'.repeat(64) : pin,
        {onConsole: bytes => { output += bytes.length; }});
      throw new Error('Invalid release reached execution');
    } catch (error) {
      if (error.message !== expected || output) throw error;
      tests.push(variant === 'good' ? 'bad-manifest' : variant);
    }
  }
  let tail = '', version = false, init = false, entry;
  const start = performance.now();
  const result = await runLinux(new URL('good/release.json', base), pin, {
    signal: AbortSignal.timeout(240000),
    shouldClose: () => init,
    onConsole(chunk) {
      for (const b of chunk) {
        if (b !== 10) { tail = (tail + String.fromCharCode(b)).slice(-512); continue; }
        const line = tail;
        tail = '';
        report(line);
        if (/Linux version 7\.2\.7\b/.test(line)) version = true;
        if (line.includes('Run /init as init process')) { init = true; entry = line; }
      }
    },
  });
  if (!version || !init) throw new Error('Sods did not reach Linux init: ' + result.nextGate?.kind);
  return {tests, version: '7.2.7', entry, retired: result.retired, milliseconds: Math.round(performance.now() - start)};
}
