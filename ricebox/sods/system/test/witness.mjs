import {runLinux} from '../linux.mjs';

export const pin = '7ae8a85018b49656c8212e4984baf9500656ee3a2ef642a149752954924729f9';

export async function witness(base, {releasePin = pin, stock = false, userspace = false, tty = false} = {}, report = () => {}) {
  const tests = [];
  for (const [variant, expected] of [
    ['good', 'Sods release identity mismatch'],
    ['missing', 'Exact Sods extent unavailable: kernel'],
    ['corrupt', 'Sods extent identity mismatch: kernel'],
  ]) {
    let output = 0;
    try {
      await runLinux(new URL(variant + '/release.json', base), variant === 'good' ? '0'.repeat(64) : releasePin,
        {onConsole: bytes => { output += bytes.length; }});
      throw new Error('Invalid release reached execution');
    } catch (error) {
      if (error.message !== expected || output) throw error;
      tests.push(variant === 'good' ? 'bad-manifest' : variant);
    }
  }
  let tail = '', version = false, reached = false, entry;
  const seen = [];
  let challenge, input, consumed = 0;
  const prompt = 'RICEBOX-TTY> ';
  const expected = () => [
    'RICEBOX-FIRST pid=1 system=Linux release=6.12.117+deb13-amd64 machine=x86_64 hidden=1',
    tty ? 'RICEBOX-TTY-OUT ' + challenge : 'RICEBOX-DEBIAN-SHELL 13.7',
    'RICEBOX-DEBIAN-EXIT 37',
  ];
  const peekOrCommit = accepted => {
    if (accepted) { ++consumed; return; }
    return input?.[consumed];
  };
  const start = performance.now();
  const result = await runLinux(new URL('good/release.json', base), releasePin, {
    signal: AbortSignal.timeout(userspace ? 900000 : 240000),
    shouldClose: () => reached,
    readConsoleByte: tty ? peekOrCommit : undefined,
    onConsole(chunk) {
      for (const b of chunk) {
        if (b !== 10) {
          tail = (tail + String.fromCharCode(b)).slice(-512);
          if (tty && !input && seen.length === 1 && tail.endsWith(prompt)) {
            // This nonce is selected only after an actual partial UART
            // prompt. It is absent from all boot or fixture artifacts.
            challenge = crypto.randomUUID();
            input = new TextEncoder().encode(
              "printf '\\n%s%s\\n' 'RICEBOX-TTY-OUT ' '" + challenge + "'; exit 37\n");
          }
          continue;
        }
        const line = tail;
        tail = '';
        report(line);
        if (userspace) {
          const clean = line.trimEnd();
          if (/Linux version 6\.12\.117\+deb13-amd64\b/.test(clean)) version = true;
          if (clean.startsWith('RICEBOX-') && !(tty && clean === prompt.trimEnd())) {
            if (clean !== expected()[seen.length]) throw new Error('Unexpected stock userspace result: ' + clean);
            seen.push(clean);
          }
          if (seen.length === expected().length) { reached = true; entry = clean; }
        } else if (stock && line.includes("KASLR disabled: 'nokaslr' on cmdline.")) {
          // The stock compressed entry prints this only after its actual
          // reverse REP MOVSQ relocation, not from our loader or initramfs.
          reached = true;
          entry = line;
        } else if (!stock) {
          if (/Linux version 7\.2\.7\b/.test(line)) version = true;
          if (line.includes('Run /init as init process')) { reached = true; entry = line; }
        }
      }
    },
  });
  if (!reached || (!stock && !version)) throw new Error('Missing Sods boot witness: ' + JSON.stringify(result.nextGate, (_, v) => typeof v === 'bigint' ? String(v) : v));
  if (tty && (!challenge || consumed !== input.length)) throw new Error('Incomplete real UART challenge');
  return {tests, scope: tty ? 'stock Debian interactive UART' : userspace ? 'stock Debian native Linux userspace' : stock ? 'stock Debian relocation' : 'Linux 7.2.7 init dispatch', entry, ...(userspace ? {seen} : {}), ...(tty ? {inputBytes: consumed} : {}), retired: result.retired, milliseconds: Math.round(performance.now() - start)};
}
