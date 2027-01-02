// A repo's shell in the page: the distribution's root in a machine of its own (a Worker), given the repo's copy. The
// repo in the shell is the repo: what it changes under /root/<repo> is written back through the store, and what is
// saved elsewhere (Forge, Git, why on the host… through the store) is put into its copy.
import * as dotfiles from '../../home/dotfiles.ts';
import {core, rootHere} from '../../api/host.ts';
import {errorText} from '../../api/errors.ts';
import {bytes} from '../../text/format.ts';
import {currentLang, t} from '../../text/i18n.ts';
import {BOX} from '../../../ricebox/distribution/runtime/guest/box.ts';
import type {Start} from '../../../ricebox/distribution/runtime/root.ts';
import {watchRootWorkerFailure} from '../../../ricebox/distribution/runtime/worker-owner.ts';
import {mirror, snapshot, type Put} from '../copy/mirror.ts';
import {WriteBack} from '../copy/write-back.ts';
import {browserRoot, type Box, type Stage} from '../userland.ts';
import {NOFLSH, USUAL, type Modes} from './keys.ts';
import {HOLDS_NOTHING, SCREEN, type End, type Holds, type Shell, type ShellEvents} from './shell.ts';

const browser = browserRoot();
const archive = browser.kind === 'archive' ? browser : null;

/** A machine started ahead, while a Prompt is only shown; it begins no shell. `wanted`: whether it still is. */
export function readyGuest(wanted: () => boolean): void {
  if (!archive) return;
  const {root} = archive;
  void rootHere().then(here => {
    if (!here.native && wanted()) void Promise.all([root.load(), boxOf('', [])]).then(([webroot, box]) => { if (wanted()) root.readyWorker(webroot, rehearsed(box)); }, () => {});
  }, () => {});
}

/** One line for where loading why is. */
function loadWords(s: Stage): string {
  const of = (got: number, all: number) => (all ? `${bytes(got)} / ${bytes(all)}` : '');
  switch (s.at) {
    case 'fetch': return `${t('Loading why ({size})', {size: of(s.got, s.of)})}${s.quiet ? ` · ${t('Waiting for reply ({n}s)', {n: s.quiet})}` : ''}`;
    case 'retry': return `${t('{why}. Resuming download (attempt {n})', {why: s.why, n: s.attempt})}${s.got ? ` ${of(s.got, s.of)}` : ''}`;
    case 'prepare': return t('Preparing…');
    case 'ready': case 'failed': return '';
  }
}

/** The person's time zone by its name, as the browser knows it: the root has every zone, so its clock reads as theirs. */
function zone(): string {
  try {
    const z = Intl.DateTimeFormat().resolvedOptions().timeZone;
    return /^[A-Za-z0-9_+-]+(\/[A-Za-z0-9_+-]+)*$/.test(z) ? z : 'UTC';
  } catch { return 'UTC'; }
}
/**
 * The box the shell runs in: the bundle ricebox writes for muk (ricebox/distribution/src/bundle.rs, the one writer for
 * every host, asked through the core: prompt/mod.rs), its shell and what it runs with said there, as for the app's
 * Prompts on the machine. What is said here is what this host lends: the tree the Worker's kernel is given, whole and
 * its own to write (the root is `/` there, the repo's copy laid in it already); root as itself; a terminal of the box's
 * own, made by muk, which is the page's screen (a colour xterm's); the person's clock and language.
 */
const boxOf = (repo: string, more: [string, string][]) => core<Box>('prompt_bundle', {
  repo, shell: {bash: true, other: false, edits: false},
  lang: currentLang(), told: {term: 'xterm-256color', zone: zone(), more: [['COLORTERM', 'truecolor'], ...more]},
  lent: {root: '/', written: true, uid: 0, gid: 0}, screen: [SCREEN.cols, SCREEN.rows], dir: BOX,
});
/** The same box to run ahead: its shell reads its settings and, with no terminal, ends at once. */
function rehearsed({config, words}: Box): Box {
  const asked = JSON.parse(config);
  asked.process.terminal = false;
  delete asked.process.consoleSize;
  asked.process.env.push('HISTFILE=');
  return {config: JSON.stringify(asked), words};
}
/** What the Worker is told to start: its box, the person's settings and the repo's copy. */
export function startMessage(repo: string, copy: Awaited<ReturnType<typeof snapshot>>, box: Box): Start {
  return {type: 'start', box, files: [...dotfiles.asFiles(), ...copy.files], dirs: copy.dirs, mirror: `/root/${repo}`,
    saves: true, ...SCREEN, drawsInput: true};
}

export class GuestShell implements Shell {
  readonly on = 'why';
  readonly stopping = false;
  readonly stopped = null;
  readonly framed = false;
  modes: Modes = USUAL;
  holds: Holds = HOLDS_NOTHING;
  #worker: Worker | null = null;
  #detach: (() => void) | null = null;
  #unmirror: (() => void) | null = null;
  #ended = false;
  /** A letter cut between two pieces is read whole. */
  #decoder = new TextDecoder();
  /** Output of an epoch before this one was flushed by a signal, and is not shown. */
  #epoch = 0;
  readonly #copy: WriteBack;
  /** Batches not yet in the store, and whether one was refused. */
  readonly #saving = new Set<Promise<void>>();
  #refused = false;
  /** Bytes of output that came, and that the Worker says it sent in all, before its exit. */
  #came = 0;
  #sent: number | null = null;
  readonly #repo: string;
  readonly #by: string;
  readonly #tell: ShellEvents;
  readonly #environment: () => Promise<[string, string][]>;

  /** `environment`: variables of the person's own for it. */
  constructor(repo: string, by: string, tell: ShellEvents, environment: () => Promise<[string, string][]>) {
    this.#repo = repo;
    this.#by = by;
    this.#tell = tell;
    this.#environment = environment;
    this.#copy = new WriteBack(repo, by, said => tell.said(said));
  }

  get live() { return !!this.#worker; }

  start(): Promise<void> { return this.#start().catch(error => this.#end({how: 'start', why: errorText(error)})); }
  async #start(): Promise<void> {
    if (!archive) throw new Error('This build only enables the Linux console in Runtime; no Forge guest is available.');
    const {root} = archive;
    // Heard from before the copy is read: what is saved while it is goes in after it.
    let saved: Put[] | null = [];
    this.#unmirror = mirror(this.#repo, this.#by, put => { if (saved) saved.push(put); else this.#worker?.postMessage(put); });
    const unwatch = root.watchLoad(stage => { if (!this.#ended) this.#tell.starting(stage.at === 'ready' ? null : loadWords(stage)); });
    const [webroot, copy, box] = await Promise.all([root.load(), snapshot(this.#repo),
      this.#environment().then(more => boxOf(this.#repo, more))]).finally(unwatch);
    if (this.#ended) return;
    const worker = root.takeReady() ?? root.worker(webroot);
    this.#own(worker);
    worker.postMessage(startMessage(this.#repo, copy, box));
    for (const put of saved) worker.postMessage(put);
    saved = null;
    this.#tell.started(copy.complete ? undefined : t('Large files and binaries excluded'));
  }

  /** Its messages and its failures are heard until its end, and nothing of it after. */
  #own(worker: Worker) {
    this.#worker = worker;
    const failure = watchRootWorkerFailure(worker, error => this.#end({how: 'halt', why: error.message}));
    worker.onmessage = ({data}: MessageEvent) => { if (this.#worker === worker) this.#heard(data); };
    this.#detach = () => { failure(); worker.onmessage = null; };
  }

  #heard(data: MessageEvent['data']) {
    if (this.#sent !== null && (data.type === 'output' || data.type === 'changes' || data.type === 'output-boundary')) {
      this.#end({how: 'halt', why: 'Data arrived after the final output boundary'});
      return;
    }
    switch (data.type) {
      case 'output':
        this.#came += data.bytes.length;
        if ((data.epoch ?? 0) >= this.#epoch) this.#tell.output(this.#decoder.decode(data.bytes, {stream: true}));
        this.#drained(data.bytes.length);
        break;
      case 'tty': this.modes = {iflag: data.iflag, lflag: data.lflag, oflag: data.oflag}; this.#tell.modes(this.modes); break;
      case 'changes': this.#save(data); break;
      case 'output-boundary': this.#sent = data.sentBytes; break;
      case 'freed':
        this.holds = {...this.holds, memory: data.after.total, spare: data.after.spare, freed: data.before.total - data.after.total};
        this.#tell.changed();
        break;
      case 'waiting':
        this.holds = {...this.holds, memory: data.memory ?? 0, spare: data.held?.spare ?? 0};
        this.#tell.waits(data.for, data.ms);
        archive?.root.keepSaved();
        break;
      case 'exit': this.#end({how: 'exit', code: data.status >> 8}); break;
      case 'error': this.#end({how: 'halt', why: data.message.split('\n')[0]}); break;
    }
  }

  /** Written back in the order it came. The next batch is asked for once this is in the store, after as long again: a
   * file written a line at a time is saved whole each time, and takes no more than half of the page. */
  #save(changes: Parameters<WriteBack['write']>[0]) {
    const began = performance.now();
    const saving = this.#copy.write(changes).then(({storeAccepted}) => { this.#refused ||= !storeAccepted; }, () => { this.#refused = true; }).then(() => {
      this.#saving.delete(saving);
      setTimeout(() => this.#worker?.postMessage({type: 'saved'}), Math.min(1000, performance.now() - began));
    });
    this.#saving.add(saving);
  }
  async lineEnded(): Promise<void> { await Promise.all(this.#saving); }

  /** Output taken in, said once a frame: what writes to the terminal goes on only as fast as the page takes it, so a
   * flood never piles up on its way here. A page that draws no frames says it as it comes, or soon. */
  #drained(n: number) {
    this.#taken += n;
    if (document.hidden) { this.#sayDrained(); return; }
    this.#frame ||= requestAnimationFrame(() => this.#sayDrained());
    this.#late ||= window.setTimeout(() => this.#sayDrained(), 250);
  }
  #sayDrained() {
    cancelAnimationFrame(this.#frame);
    clearTimeout(this.#late);
    this.#frame = this.#late = 0;
    this.#worker?.postMessage({type: 'drained', n: this.#taken});
    this.#taken = 0;
  }
  #taken = 0;
  #frame = 0;
  #late = 0;

  async input(text: string): Promise<void> {
    const said = new TextEncoder().encode(text);
    if (said.length) this.#worker?.postMessage({type: 'input', bytes: said}, [said.buffer]);
  }
  endOfInput() { this.#worker?.postMessage({type: 'input', bytes: new Uint8Array(0)}); }

  /**
   * As a terminal's line discipline does, a signal flushes what was written and not yet shown, unless the program set
   * NOFLSH: ^C stands where the run was cut, not under the megabyte a flood had on its way.
   */
  signal(number: number): boolean {
    if (this.modes.lflag & NOFLSH) this.#worker?.postMessage({type: 'interrupt', sig: number});
    else {
      this.#decoder = new TextDecoder();
      this.#worker?.postMessage({type: 'interrupt', sig: number, flush: ++this.#epoch});
    }
    return true;
  }
  free() { this.#worker?.postMessage({type: 'free'}); }

  /** The Worker and every process in it end at once. */
  async stop(): Promise<void> { this.#end({how: 'stop'}); }

  #end(end: End) {
    if (this.#ended) return;
    this.#ended = true;
    this.#unmirror?.();
    this.#detach?.();
    this.#worker?.terminate();
    this.#worker = null;
    cancelAnimationFrame(this.#frame);
    clearTimeout(this.#late);
    this.holds = HOLDS_NOTHING;
    this.#tell.ended(end, this.#sent === null ? undefined : Promise.all(this.#saving).then(() =>
      this.#came !== this.#sent ? 'Final output prefix was not received completely' : this.#refused ? 'Repository writeback did not complete successfully' : null));
  }
}
