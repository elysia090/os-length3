// The Worker a page runs a root in: a Linux machine (machine.ts) whose root is the packs, one box at its
// terminal, and one directory kept in step with the page.
import {range, sha256} from '../../../host/platform.ts';
import {BOX} from './box.ts';
import {openGuest, type Guest, type SavedGuest} from './machine.ts';
import {packedTree, TreeMirror} from './tree.ts';
import {OwnEcho, type Modes} from './own-echo.ts';
import {openDecoder} from '../release/pack-codec.ts';
import {packReader} from '../release/pack-reader.ts';
import {FileTree} from '../../../sods/src/sdk/tree.ts';
import type {MachineBytes} from '../../format/machine.ts';
import type {Packed} from '../../format/mount.ts';

/** What every guest of a root starts from. */
export interface Ready {
  type: 'ready';
  root: {index: Packed; url: string};
  /** The machine's parts, its compiler as the page compiled it; and what it starts from: a kernel and its first
   * program, or a machine saved after they had started. */
  machine: Pick<MachineBytes, 'decoder' | 'muk'> & {compiler: WebAssembly.Module;
    start: Pick<MachineBytes, 'kernel' | 'init'> | {state: Blob; code: WebAssembly.Module; handles: SavedGuest['handles']}};
  /** A box run and gone before the first is asked for, so that the browser has compiled what starting one runs. */
  rehearsal?: Start['box'];
}
/** A box and what lies in the root beside the packs. */
export interface Start {
  type: 'start';
  /** config.json, and the words muk is run with (../../src/bundle.rs). */
  box: {config: string; words: string[]};
  files?: {path: string; bytes: Uint8Array; mode?: number}[];
  dirs?: string[];
  links?: {path: string; target: string}[];
  /** The directory kept in step with the page. */
  mirror?: string;
  /** The page answers `saved` to each batch of changes, and hears the next one then. */
  saves?: boolean;
  /** `false`: three pipes in place of a terminal. */
  terminal?: boolean;
  cols?: number;
  rows?: number;
  /** The page draws what it sends as it sends it. */
  drawsInput?: boolean;
}
/** What the page posts. A Worker is told `ready` once and `start` once after it. */
export type Posted = Ready | Start
  | {type: 'input'; bytes: Uint8Array}
  | {type: 'eof' | 'free'}
  | {type: 'interrupt'; sig?: number; flush?: number}
  | {type: 'terminal-resize'; cols: number; rows: number}
  /** So many bytes of output were taken in. */
  | {type: 'drained'; n: number}
  /** One batch of changes was saved, or refused. */
  | {type: 'saved'}
  /** A change of the mirrored directory from outside: bytes, a directory, or null for what went. */
  | {type: 'put'; path: string; what: Uint8Array | null | 'dir'};

const post = (message: object, transfer: Transferable[] = []) => self.postMessage(message, {transfer});
let failed = false;
function fail(error: unknown): void {
  if (failed) return;
  failed = true;
  post({type: 'error', message: error instanceof Error ? `${error.message}\n${error.stack}` : String(error)});
}

const RAM = 512 << 20;
const INTERRUPT = 2, KILL = 9;

/** Past so much on its way to the page and not yet taken in there, what writes to the terminal waits. */
const MOST = 1 << 20;
let onItsWay = 0, room: (() => void) | null = null;
let sent = 0;

/** The terminal's settings as last heard, for a page that draws its own input. */
let modes: Modes = {iflag: 0x500, oflag: 5, lflag: 0x8a3b};
let echo: OwnEcho | null = null;

interface Opened { guest: Guest; root: ReturnType<typeof packedTree>; kept: FileTree }
let opened: Promise<Opened> | null = null;
let mirror: TreeMirror | null = null;

/** Changes the page has not yet said it saved, where it says so. */
let unsaved = 0, saves = false;
/** Send what changed. A file is sent whole, and a program may write one a line at a time: what changed meanwhile goes
 * once the page has saved what it has, or `now`. */
function report(now = false): void {
  if (unsaved && !now) return;
  const changes = mirror?.changes();
  if (!changes) return;
  if (saves) unsaved++;
  post({type: 'changes', ...changes}, changes.files.map(file => file.bytes.buffer as ArrayBuffer));
}
/** Whether a shell says in `bytes` that the line it ran has ended (OSC 133;D). */
const ENDED = new TextEncoder().encode('\x1b]133;D');
function lineEnded(bytes: Uint8Array): boolean {
  for (let at = bytes.indexOf(ENDED[0]!); at >= 0; at = bytes.indexOf(ENDED[0]!, at + 1))
    if (ENDED.every((byte, n) => bytes[at + n] === byte)) return true;
  return false;
}
let epoch = 0;
/** What a rehearsal says is for no one, and it goes as soon as the box itself is asked for. */
let quietly = false, awaited = false, cutShort: (() => void) | null = null;
function show(bytes: Uint8Array, fd = 1): void {
  if (!bytes.length || quietly) return;
  // A page that shows a line run as ended has what it wrote.
  report(lineEnded(bytes));
  // Its own copy where it is a part of a larger one, so it can be handed over.
  if (bytes.byteLength !== bytes.buffer.byteLength) bytes = bytes.slice();
  onItsWay += bytes.length;
  sent += bytes.length;
  post({type: 'output', fd, bytes, epoch}, [bytes.buffer as ArrayBuffer]);
}

async function open({root: {index, url}, machine, rehearsal}: Ready): Promise<Opened> {
  const from = machine.start, state = 'state' in from ? from.state.arrayBuffer() : null;
  const root = packedTree(index, packReader(index, url, {range, digest: sha256, decode: await openDecoder(machine.decoder)}));
  const kept = new FileTree();
  root.tree.put(`${BOX}/muk`, machine.muk, 0o755);
  const full = () => { if (onItsWay > MOST) return new Promise<void>(resolve => { room = resolve; }); };
  const start = 'state' in from ? {...from, state: new Uint8Array(await state!)}
    : {image: from.kernel as Uint8Array<ArrayBuffer>, init: from.init, ramBytes: RAM};
  const guest = await openGuest(machine.compiler, start, {root: root.tree, kept}, {
    output(bytes, at) {
      epoch = at;
      show(echo ? echo.shown(bytes) : bytes);
      return full();
    },
    errors(bytes) { show(bytes, 2); return full(); },
    modes(now) { modes = now; post({type: 'tty', ...now}); },
    idle() { if (echo) show(echo.rested()); report(); },
    waits(why) {
      const spare = root.held(), memory = guest.memory() + spare;
      post({type: 'waiting', for: why.for, ms: why.for === 'time' ? why.milliseconds : 0, memory, held: {spare}});
    },
  });
  void guest.done.then(() => { if (guest.failure) fail(guest.failure); });
  await guest.ready();
  if (rehearsal) {
    root.tree.put(`${BOX}/config.json`, new TextEncoder().encode(rehearsal.config));
    quietly = true;
    const ended = guest.run({argv: [`${BOX}/muk`, ...rehearsal.words], terminal: false});
    guest.end();
    cutShort = () => guest.signal(KILL);
    if (awaited) cutShort();
    await ended;
    cutShort = null;
    await guest.forget();
    quietly = false;
  }
  return {guest, root, kept};
}

async function start({guest, root: {tree}, kept}: Opened, {box, files = [], dirs = [], links = [], mirror: directory, saves: answers = false, terminal, cols, rows, drawsInput}: Start) {
  saves = answers;
  if (drawsInput) echo = new OwnEcho();
  /** The tree a path belongs to, and its name there. */
  const place = (path: string): [FileTree, string] =>
    directory && path.startsWith(directory + '/') ? [kept, path.slice(directory.length)] : [tree, path];
  if (directory) tree.directory(directory);
  for (const path of dirs) { const [to, name] = place(path); to.directory(name); }
  for (const {path, bytes, mode} of files) { const [to, name] = place(path); to.put(name, bytes, mode); }
  for (const {path, target} of links) { const [to, name] = place(path); to.discard(name); to.symlink(name, target); }
  tree.put(`${BOX}/config.json`, new TextEncoder().encode(box.config));
  if (directory) mirror = new TreeMirror(kept);
  // A box that asks for a terminal has one of its own, made by muk.
  const its: boolean = terminal !== false && JSON.parse(box.config).process?.terminal === true;
  const socket = its ? `${BOX}/terminal` : '';
  const words = its ? [box.words[0]!, '--console-socket', socket, ...box.words.slice(1)] : box.words;
  const status = await guest.run({argv: [`${BOX}/muk`, ...words], directory, terminal, socket, cols, rows});
  if (echo) show(echo.rested());
  report(true);
  post({type: 'output-boundary', sentBytes: sent});
  post({type: 'exit', status});
}

/** Messages after `start` take effect in their order, once the guest is there. */
let turn = Promise.resolve();
async function act(message: Exclude<Posted, Ready | Start | {type: 'drained' | 'saved'}>): Promise<void> {
  const {guest, root} = await opened!;
  switch (message.type) {
    case 'input': if (message.bytes.length) { echo?.typed(message.bytes, modes); guest.input(message.bytes); } else guest.end(); break;
    case 'eof': guest.end(); break;
    case 'interrupt': guest.signal(message.sig ?? INTERRUPT, message.flush); break;
    case 'terminal-resize': guest.resize(message.cols, message.rows); break;
    case 'put': mirror?.put(message.path, message.what); break;
    case 'free': {
      const total = guest.memory(), spare = root.free();
      post({type: 'freed', before: {total: total + spare, spare}, after: {total, spare: 0}});
      break;
    }
  }
}

self.onmessage = ({data}: MessageEvent<Posted>) => {
  if (data.type === 'drained') {
    onItsWay = Math.max(0, onItsWay - data.n);
    if (onItsWay <= MOST) { room?.(); room = null; }
    return;
  }
  if (data.type === 'saved') { unsaved--; report(); return; }
  if (data.type === 'ready') {
    if (opened) fail(new Error('A guest is ready already'));
    else (opened = open(data)).catch(fail);
    return;
  }
  if (!opened) { fail(new Error('No guest is ready')); return; }
  if (data.type === 'start') {
    if (awaited) { fail(new Error('A guest is started once')); return; }
    awaited = true;
    cutShort?.();
    turn = turn.then(async () => { void start(await opened!, data).catch(fail); }).catch(fail);
  } else turn = turn.then(() => act(data)).catch(fail);
};
