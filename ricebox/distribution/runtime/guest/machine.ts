// A Linux machine at whose terminal one program runs: the root it is lent stays as it is served, what is written
// goes to its memory, and one directory is the host's own tree. This is the host's half of muk/src/init/session.c.
// It knows nothing of Workers, pages or products.
import {startMachine, resumeMachine, virtioChannels, virtioFiles, type Device, type LinuxBoot, type SavedMachine} from '../../../sods/src/sdk/index.ts';
import type {FileTree} from '../../../sods/src/sdk/tree.ts';

type Compiler = Parameters<typeof startMachine>[0];
export interface TerminalModes { iflag: number; oflag: number; lflag: number }
/** For typed input, for so many milliseconds to pass, or for something else. */
export type Waiting = {for: 'input'} | {for: 'time'; milliseconds: number} | {for: 'other'};
export interface GuestEvents {
  /** Bytes the terminal shows, of the output epoch last asked for. A promise holds the guest's output back. */
  output(bytes: Uint8Array<ArrayBuffer>, epoch: number): void | Promise<void>;
  /** What a program without a terminal says on its third descriptor. */
  errors?(bytes: Uint8Array<ArrayBuffer>): void | Promise<void>;
  modes?(modes: TerminalModes): void;
  /** The guest has nothing to do. */
  idle?(): void;
  /** The guest has nothing to do, and this is why the program in front waits. */
  waits?(why: Waiting): void;
}
export interface GuestProgram {
  argv: readonly string[];
  /** All of its environment, else what Linux gives its first program. */
  env?: readonly string[];
  /** Where it starts, else at the root. */
  cwd?: string;
  /** Without one it has three pipes. */
  terminal?: boolean;
  /** Where the program hands over a terminal it makes itself, as muk does for a box that asks for one. */
  socket?: string;
  /** Where the kept tree is mounted. The root must have this directory. */
  directory?: string;
  cols?: number;
  rows?: number;
}
/** What a new machine starts from. */
export interface GuestBoot extends Pick<LinuxBoot, 'image' | 'ramBytes'> { init: Uint8Array }
/** A machine saved while no program ran, and what it had open. */
export interface SavedGuest extends SavedMachine { handles: [number, string][] }
/** The same to start from: its code may be compiled already. */
type StartedGuest = Omit<SavedGuest, 'code'> & {code: SavedMachine['code'] | WebAssembly.Module};
/** What it is given: its root, the directory it keeps and, if it has a network, its card. */
export interface GuestParts { root: FileTree; kept: FileTree; network?: Device }

// Packed session frames in muk/src/init/port.h and session.c. There is
// no padding between the kind, little-endian length and payload.
const U16 = Uint16Array.BYTES_PER_ELEMENT, U32 = Uint32Array.BYTES_PER_ELEMENT;
const FRAME_HEADER = 1 + U32;
const TIME_OFFSET = 2 * U16; // columns and rows
const SEED_OFFSET = TIME_OFFSET + BigUint64Array.BYTES_PER_ELEMENT;
const SEED_BYTES = 32;
const EPOCH_OFFSET = 2; // signal and output-discard flag
const INPUT_CHUNK = 4096; // one interactive chunk per frame, like guest output
const encoder = new TextEncoder(), decoder = new TextDecoder();
const COMMAND = 'console=ttyS0 quiet nokaslr mitigations=off pci=conf1 panic=-1';

export async function openGuest(compiler: Compiler, start: GuestBoot | StartedGuest, parts: GuestParts, events: GuestEvents) {
  const root = virtioFiles({name: 'root', tree: parts.root, readOnly: true});
  const kept = virtioFiles({name: 'work', tree: parts.kept});
  let send!: (bytes: Uint8Array) => void;
  let ready = Promise.withResolvers<void>(), ended: PromiseWithResolvers<number> | null = null;
  let epoch = 0, wanted = 0, started = false, terminal = false, stirred = true;
  let partial = new Uint8Array(0);
  function frame(kind: string, ...parts: Uint8Array[]) {
    const length = parts.reduce((n, part) => n + part.length, 0), bytes = new Uint8Array(FRAME_HEADER + length);
    bytes[0] = kind.charCodeAt(0);
    new DataView(bytes.buffer).setUint32(1, length, true);
    let at = FRAME_HEADER;
    for (const part of parts) { bytes.set(part, at); at += part.length; }
    stirred = true;
    send(bytes);
  }
  /** What is for the program goes after its start, which waits for the guest to be up. */
  function tell(kind: string, ...parts: Uint8Array[]) {
    if (started) frame(kind, ...parts);
    else ready.promise.then(() => frame(kind, ...parts), () => {});
  }
  function hear(kind: string, data: Uint8Array<ArrayBuffer>): void | Promise<void> {
    const word = (at: number) => new DataView(data.buffer, data.byteOffset).getUint32(at, true);
    if (kind !== 'A') stirred = true;
    if (kind === 'O') { if (epoch === wanted) return events.output(data, epoch); }
    else if (kind === 'N') return events.errors?.(data);
    else if (kind === 'T') events.modes?.({iflag: word(0), oflag: word(U32), lflag: word(2 * U32)});
    else if (kind === 'F') epoch = word(0);
    else if (kind === 'A') {
      answered = machine.work().retired;
      if (started) events.waits?.(word(0) === 1 ? {for: 'input'} : word(0) === 2 ? {for: 'time', milliseconds: word(U32)} : {for: 'other'});
    } else if (kind === 'R') { if (epoch !== wanted) epoch = wanted; ready.resolve(); }
    else if (kind === 'X') { const exit = ended; ended = null; started = false; ready = Promise.withResolvers(); exit?.resolve(word(0)); }
    else if (kind === '!') fail(new Error('the guest could not start: ' + decoder.decode(data)));
    else fail(new Error('a frame of the guest is not known'));
  }
  const channel = virtioChannels([{name: 'session', attached(to) { send = to; }, async receive(bytes) {
    if (partial.length) { const joined = new Uint8Array(partial.length + bytes.length); joined.set(partial); joined.set(bytes, partial.length); bytes = joined; }
    let at = 0;
    while (bytes.length - at >= FRAME_HEADER) {
      const length = new DataView(bytes.buffer, bytes.byteOffset + at).getUint32(1, true);
      if (bytes.length - at - FRAME_HEADER < length) break;
      const held = hear(String.fromCharCode(bytes[at]!), bytes.slice(at + FRAME_HEADER, at + FRAME_HEADER + length));
      if (held) await held;
      at += FRAME_HEADER + length;
    }
    partial = bytes.slice(at);
  }}]);
  const devices: Device[] = [root, kept, channel, ...(parts.network ? [parts.network] : [])];
  let machine: Awaited<ReturnType<typeof startMachine>>;
  if ('state' in start) {
    root.restore(start.handles);
    machine = await resumeMachine(compiler, start, devices);
    ready.resolve();
  } else machine = await startMachine(compiler, {image: start.image, initrd: initialRoot(start.init), ramBytes: start.ramBytes,
    commandLine: COMMAND, realtime: true, devices});

  let failure: unknown;
  const abort = new AbortController();
  function fail(error: unknown) {
    failure ??= error;
    ready.reject(failure); ended?.reject(failure);
    abort.abort();
  }
  ready.promise.catch(() => {});
  let console = '';
  // Asking wakes the guest for a moment, so it is asked once after something
  // passed or much was done, and not about a pause that is over at once.
  const MIN_IDLE_MS = 20, REQUERY_INSTRUCTIONS = 5_000_000n;
  let answered = 0n;
  function rested(milliseconds: number) {
    drain();
    if (started) events.idle?.();
    if (!started || !terminal || milliseconds < MIN_IDLE_MS || (!stirred && machine.work().retired - answered < REQUERY_INSTRUCTIONS)) return;
    frame('Q');
    stirred = false;
    answered = machine.work().retired;
  }
  const CONSOLE_TAIL = 4096; // retain a bounded suffix for halt diagnostics
  const drain = () => { for (let byte; (byte = machine.transmit()) !== undefined;) console = (console + String.fromCharCode(byte)).slice(-CONSOLE_TAIL); };
  let pause = Promise.withResolvers<void>(), quiet = Promise.withResolvers<void>(), held = Promise.resolve();
  quiet.promise.catch(() => {});
  /** The machine runs until it is closed; between stretches it may be saved. */
  const done = (async () => {
    try {
      for (;;) {
        await held;
        if (abort.signal.aborted) return;
        const stretch = new AbortController(), stop = () => stretch.abort();
        abort.signal.addEventListener('abort', stop);
        pause = Promise.withResolvers();
        void pause.promise.then(stop);
        const how = await machine.live!({signal: stretch.signal, idle: rested});
        abort.signal.removeEventListener('abort', stop);
        drain();
        quiet.resolve();
        if (how === 'halted') throw new Error('Linux stopped: ' + console.trim().split('\n').slice(-3).join(' '));
      }
    } catch (error) { fail(error); quiet.reject(error); }
    finally { machine.discard(); }
  })();

  return {
    done,
    /** The guest is up and no program runs. */
    ready: () => ready.promise,
    /** Run one program at the terminal. Resolves with its wait status. */
    run({argv, env = [], cwd = '', terminal: atTerminal = true, socket = '', directory = '', cols = 80, rows = 24}: GuestProgram): Promise<number> {
      if (ended) throw new Error('a program is running');
      const exit = ended = Promise.withResolvers<number>();
      exit.promise.catch(() => {});
      void ready.promise.then(() => {
        const head = new Uint8Array(SEED_OFFSET + SEED_BYTES), view = new DataView(head.buffer);
        if (atTerminal) { view.setUint16(0, cols, true); view.setUint16(U16, rows, true); }
        view.setBigUint64(TIME_OFFSET, BigInt(Date.now()), true);
        crypto.getRandomValues(head.subarray(SEED_OFFSET));
        started = true;
        terminal = atTerminal;
        frame('S', head, encoder.encode([directory, cwd, socket, ...env, ...argv].join('\0') + '\0'));
      }, exit.reject);
      return exit.promise;
    },
    input(bytes: Uint8Array) { for (let at = 0; at < bytes.length; at += INPUT_CHUNK) tell('I', bytes.slice(at, at + INPUT_CHUNK)); },
    end() { tell('E'); },
    resize(cols: number, rows: number) { tell('W', new Uint8Array(new Uint16Array([cols, rows]).buffer)); },
    /** Send a signal to the foreground and forget unread input. With a new
     * epoch, output written before the signal is dropped as well. */
    signal(number: number, next?: number) {
      const data = new Uint8Array(EPOCH_OFFSET + U32);
      data[0] = number;
      if (next !== undefined) { data[1] = 1; wanted = next; new DataView(data.buffer).setUint32(EPOCH_OFFSET, next, true); }
      tell('K', data);
    },
    /** What the guest knows of the files it is lent goes, but for the directories it has mounted: they may be others
     * from here on. While no program runs. */
    async forget(): Promise<void> {
      await ready.promise;
      if (ended) throw new Error('a program is running');
      ready = Promise.withResolvers();
      ready.promise.catch(() => {});
      frame('D');
      await ready.promise;
    },
    /** Copy the machine while no program runs. The copy may be lent other files. */
    async save(): Promise<SavedGuest> {
      await this.forget();
      if (ended) throw new Error('a program is running');
      const resume = Promise.withResolvers<void>();
      held = resume.promise;
      quiet = Promise.withResolvers();
      pause.resolve();
      try { await quiet.promise; return {...machine.save(), handles: root.handles()}; }
      finally { resume.resolve(); }
    },
    /** Bytes held: its memory grows as the guest first uses it. */
    memory: () => machine.resources().memoryBytes,
    work: () => machine.work(),
    close() { abort.abort(); return done; },
    get failure() { return failure; },
  };
}
export type Guest = Awaited<ReturnType<typeof openGuest>>;

/** The kernel's first root: its first program, a console for it, and what else is in it by name and mode, as an archive
 * in the cpio form Linux reads. */
export function initialRoot(init: Uint8Array, more: readonly [name: string, mode: number, bytes?: Uint8Array][] = []): Uint8Array<ArrayBuffer> {
  const parts: Uint8Array[] = [];
  let length = 0, inode = 1;
  const push = (bytes: Uint8Array) => { const pad = -bytes.length & 3; parts.push(bytes, new Uint8Array(pad)); length += bytes.length + pad; };
  const add = (name: string, mode: number, data: Uint8Array = new Uint8Array(0), major = 0, minor = 0) => {
    const fields = [inode++, mode, 0, 0, 1, 0, data.length, 0, 0, major, minor, name.length + 1, 0];
    push(encoder.encode('070701' + fields.map(n => n.toString(16).padStart(8, '0')).join('') + name + '\0'));
    push(data);
  };
  const DIRECTORY = 0o040755, PROGRAM = 0o100755, DEVICE = 0o020600;
  add('dev', DIRECTORY);
  add('dev/console', DEVICE, undefined, 5, 1);
  add('init', PROGRAM, init);
  for (const [name, mode, bytes] of more) add(name, mode, bytes);
  add('TRAILER!!!', 0);
  const out = new Uint8Array(length);
  let at = 0;
  for (const part of parts) { out.set(part, at); at += part.length; }
  return out;
}
