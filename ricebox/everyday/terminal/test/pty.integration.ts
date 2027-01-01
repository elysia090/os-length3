import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {setTimeout as delay} from 'node:timers/promises';
import {Worker as NodeWorker} from 'node:worker_threads';
import type {GuestEvent} from '../../surface/test/wayland/support/worker-events.ts';

// Run from the fresh offline npm consumer, with its exact installed Worker and a machine as staged for a page.
const {createRoot} = await import(import.meta.resolve('ricebox')) as typeof import('../../../distribution/runtime/root.ts');
const {shellStart} = await import(new URL('./shell-fixture.ts', import.meta.url).href) as typeof import('../../surface/test/wayland/browser/shell-fixture.ts');
const {guestScreen} = await import(new URL('./screen.ts', import.meta.url).href) as typeof import('../screen.ts');
const {terminalStream} = await import(new URL('./terminal-stream.mts', import.meta.url).href) as typeof import('../../surface/test/wayland/browser/terminal-stream.mts');
const [parts, shell, ...extra] = process.argv.slice(2);
assert.ok(parts && shell && !extra.length, 'pass STAGED_MACHINE STATIC_BUSYBOX');
const read = (path: string) => new Uint8Array(readFileSync(path));
const busybox = read(shell);
const entry = new URL('./guest/guest.worker.js', import.meta.resolve('ricebox')).href;
const bridge = new URL('data:text/javascript,' + encodeURIComponent([
  "import {parentPort, workerData} from 'node:worker_threads';",
  "globalThis.self = {postMessage(value, {transfer=[]}={}) {",
  "  parentPort.postMessage(value, transfer);",
  "}};",
  "await import(workerData.entry);",
  "parentPort.on('message', data => self.onmessage({data}));",
].join('\n')));
const root = createRoot({
  base: '/fixture/', usedKey: 'everyday-terminal-test-used', message: key => key, missing: () => 'No default root', errorText: String,
});
const OriginalWorker = globalThis.Worker;
Object.assign(globalThis, {location: {href: 'http://fixture/'}, Worker: class {
  constructor(url: URL) {
    assert.equal(url.href, entry);
    return new NodeWorker(bridge, {workerData: {entry}});
  }
}});
const part = (name: string) => read(`${parts}/${name}`);
const machine = {compiler: await WebAssembly.compile(part('compiler')), decoder: part('decoder'), muk: part('muk'), start: {kernel: part('kernel'), init: part('init')}};
let worker: NodeWorker;
try { worker = root.worker({root: {index: {codec: 'zstd', packs: [], dirs: [], links: [], files: []}, url: 'file:///'}, machine}) as unknown as NodeWorker; }
finally { globalThis.Worker = OriginalWorker; }

type Output = Extract<GuestEvent, {type: 'output'}>;
const messages: GuestEvent[] = [], errors: unknown[] = [], output: Output[] = [];
const screen = guestScreen(53, 12);
const stream = terminalStream(text => screen.write(text), () => screen.discardPartial());
function hasInk(needle: string, fg: number) {
  return screen.lines.some(row => {
    // Both fixture witnesses are ASCII; indices are screen cell positions.
    const start = row.chars.join('').indexOf(needle);
    return start >= 0 && row.st.slice(start, start + needle.length).every(st => screen.styles.of(st).fg === fg);
  });
}
const encoder = new TextEncoder();
const send = (text: string) => worker.postMessage({type: 'input', bytes: encoder.encode(text)});
let received = 0;
const command = (text: string) => send(text + '\n');
const text = (epoch?: number, from = 0) => Buffer.concat(output.slice(from)
  .filter(m => epoch === undefined || m.epoch === epoch).map(m => m.bytes)).toString('utf8');
const waits = (from: number, reason: 'input' | 'time') => messages.slice(from).some(m => m.type === 'waiting' && m.for === reason);
const ICANON = 2, ECHO = 8;
worker.on('error', e => errors.push(e));
worker.on('message', (msg: GuestEvent) => {
  messages.push(msg);
  if (msg.type === 'error') errors.push(new Error(msg.message));
  if (msg.type === 'output') {
    received += msg.bytes.length;
    if (received > 64 * 1024) {
      if (!errors.length) errors.push(new Error('Terminal fixture output exceeded its budget'));
      return;
    }
    output.push({...msg, bytes: Buffer.from(msg.bytes)});
    try { stream.accept(msg.bytes, msg.epoch); }
    catch (error) { errors.push(error); return; }
    worker.postMessage({type: 'drained', n: msg.bytes.length});
  }
  if (msg.type === 'output-boundary') {
    try { stream.seal(msg.sentBytes); }
    catch (error) { errors.push(error); }
  }
});
async function until(label: string, ready: () => boolean) {
  const deadline = performance.now() + 20_000;
  while (!ready()) {
    if (errors.length) throw new AggregateError(errors, label + ': ' + text());
    if (performance.now() >= deadline) throw new Error('Timed out: ' + label + ': ' + text());
    await delay(10);
  }
  if (errors.length) throw new AggregateError(errors, label + ': ' + text());
}
const inputMode = () => (messages.findLast(m => m.type === 'tty')?.lflag ?? (ICANON | ECHO)) & (ICANON | ECHO);
try {
  const resize = (cols: number, rows: number) => worker.postMessage({type: 'terminal-resize', cols, rows});
  worker.postMessage({...shellStart(busybox), cols: 53, rows: 12});
  await until('real interactive prompt', () => waits(0, 'input') && text().includes('everyday$'));
  const promptMode = inputMode();

  const first = messages.length;
  command("printf '<tty:%s>\\n' \"$(/bin/busybox tty)\"; printf '<size:%s>\\n' \"$(/bin/busybox stty size)\"; printf '\\033[31mtty-color\\033[0m\\n'");
  await until('guest ioctl geometry and literal ANSI output', () =>
    waits(first, 'input') && text().includes('<tty:/dev/pts/0>') && text().includes('<size:12 53>') && text().includes('\x1b[31mtty-color\x1b[0m'));
  assert.ok(hasInk('tty-color', 1));

  {
    const beforeTrap = messages.length;
    // An ordinary foreground program; interactive ash's own line editor
    // handles WINCH while reading its prompt, so it isn't the witness.
    const windowProbe = [
      'hits=0',
      'trap \'hits=$((hits+1)); printf "<winch:%s>\\n" "$(/bin/busybox stty size)"\' WINCH',
      'printf "<probe:%s>\\n" "$(/bin/busybox stty size)"',
      'while :; do if IFS= read -r line; then',
      '  case "$line" in',
      '    stop) break;;',
      '    count) printf "<size-after:%s hits:%s>\\n" "$(/bin/busybox stty size)" "$hits";;',
      '    hold) printf "<hold>\\n"; /bin/busybox sleep 1;;',
      '  esac',
      'fi; done',
    ].join('\n');
    command("/bin/busybox sh -c '" + windowProbe.replaceAll("'", "'\\''") + "'");
    await until('foreground child traps WINCH before its input wait', () =>
      waits(beforeTrap, 'input') && text().includes('<probe:12 53>'));
    resize(93, 31);
    await until('live resize and guest WINCH ioctl', () => text().includes('<winch:31 93>'));
    resize(93, 31);
    const beforeReadback = messages.length;
    command('count');
    await until('guest reads same geometry and exactly one signal after the same size again', () =>
      waits(beforeReadback, 'input') && text().includes('<size-after:31 93 hits:1>'));

    // Back to the starting size, which the screen below has.
    const beforeHold = messages.length;
    command('hold');
    await until('foreground guard sleeps before it can read more input', () =>
      waits(beforeHold, 'time') && text().includes('<hold>'));
    command('count'); // Already in FIFO when the resize command is admitted.
    resize(53, 12);
    await until('resize signals again without discarding already queued input', () =>
      text().includes('<winch:12 53>') && text().includes('<size-after:12 53 hits:2>'));
    assert.ok(output.every(m => m.epoch === 0));
    command('stop');
  }

  const beforeRaw = messages.length;
  command("/bin/busybox stty -icanon -echo min 1 time 0; " +
    "printf '\\033[?1049h\\033[H\\033[32malt-screen\\033[0m\\n<r%s>\\n' aw; " +
    "byte=$(/bin/busybox dd bs=1 count=1 2>/dev/null); /bin/busybox stty icanon echo; " +
    "printf '\\033[?1049l<read:%s>\\n' \"$byte\"; " +
    "IFS= read -r cooked; printf '<line:%s>\\n' \"$cooked\"");
  await until('raw no-echo guest read blocks', () =>
    inputMode() === 0 && text().includes('<raw>') && waits(beforeRaw, 'input'));
  assert.ok(screen.alternate && hasInk('alt-screen', 2));
  const beforeKey = messages.length;
  send('q'); // Deliberately no Enter afterward.
  await until('one raw byte read and a canonical read blocks in the same command', () =>
    waits(beforeKey, 'input') && inputMode() === (ICANON | ECHO) && text().includes('<read:q>'));
  assert.ok(!screen.alternate && !hasInk('alt-screen', 2) && screen.text().includes('<read:q>'));
  const beforeCooked = messages.length;
  command('cooked-answer');
  await until('the cooked line is read and the normal shell prompt resumes', () =>
    waits(beforeCooked, 'input') && inputMode() === promptMode && text().includes('<line:cooked-answer>'));

  const beforeHidden = messages.length;
  command("/bin/busybox stty -echo; printf '<h%s>\\n' ush; IFS= read -r value; " +
    "/bin/busybox stty echo; printf '<length:%s>\\n' \"${#value}\"");
  await until('canonical no-echo input', () => waits(beforeHidden, 'input') && text().includes('<hush>') &&
    inputMode() === ICANON);
  command('hidden-value');
  await until('guest consumed the masked line', () => text().includes('<length:12>'));
  assert.ok(!text().includes('hidden-value'));

  const beforeSleep = messages.length;
  command("printf '<s%s>\\n' leep; /bin/busybox sleep 30");
  await until('guest foreground sleep', () => text().includes('<sleep>') &&
    messages.slice(beforeSleep).some(m => m.type === 'waiting' && m.for === 'time' && m.ms >= 20_000));
  const beforeSignal = messages.length;
  worker.postMessage({type: 'interrupt', sig: 2, flush: stream.flush()});
  await until('Ctrl-C returned to a live prompt without waiting for sleep', () =>
    waits(beforeSignal, 'input') && inputMode() === promptMode && text(1).includes('everyday$'));
  const beforeRecovery = messages.length;
  command("printf '<after:%s>\\n' \"$((6*7))\"");
  await until('the same shell is usable after Ctrl-C', () => waits(beforeRecovery, 'input') &&
    text(1).includes('<after:42>') && !text(0).includes('<after:42>'));

  assert.ok(screen.text().includes('<after:42>'));
  command('exit');
  await until('guest exit', () => messages.some(m => m.type === 'exit'));
  assert.equal(messages.find(m => m.type === 'exit')?.status, 0);
  assert.equal(stream.sealed, true);
  stream.close();
  const boundary = messages.findIndex(m => m.type === 'output-boundary');
  assert.ok(boundary !== -1 && boundary < messages.findIndex(m => m.type === 'exit'));
  const outputEnd = messages[boundary];
  assert.equal(outputEnd.type, 'output-boundary');
  assert.equal(outputEnd.sentBytes, received);
  assert.ok(!messages.slice(boundary + 1).some(m => m.type === 'output'));
  console.log(JSON.stringify({installedGuestWorker: true, rows: 12, cols: 53, resizedTo: [93, 31], windowSignals: 2, outputBytes: received}));
} finally { await worker.terminate(); }
