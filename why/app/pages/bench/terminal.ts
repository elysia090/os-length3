import * as dotfiles from '../../../home/dotfiles.ts';
import {agentUse} from '../../../device/agent-key.ts';
import {onChange, onPathsChanging, store} from '../../../repo/repos.ts';
import {h} from '../../ui/dom.ts';
import {bytes} from '../../../text/format.ts';
import {core, promptOpen, rootFetch, rootHere, rootStatus, type Holding, type NativePromptExit, type Stopped} from '../../../api/host.ts';
import {currentLang, onLang, t, tn} from '../../../text/i18n.ts';
import {localRepoRevisionIsCurrent} from '../../../api/client.ts';
import type {RepoViewRevision} from '../../../api/repo-capture.ts';
import {repoPath} from '../../../api/repo-view.ts';
import {browserRoot, type Box, type PreparedRoot, type Stage} from '../../../prompt/userland.ts';
import type {ArchiveRoot, IndexedRoot} from '../../../prompt/browser-root.ts';
import {BOX} from '../../../../ricebox/distribution/runtime/guest-box.ts';
import type {ActivationStart} from '../../../../ricebox/distribution/runtime/published-client.ts';
import {retireRootWorker} from '../../../../ricebox/distribution/runtime/retire-worker.ts';
import {watchRootWorkerFailure} from '../../../../ricebox/distribution/runtime/worker-owner.ts';
import {every} from '../../../api/runs.ts';
import {errorText} from '../../../api/errors.ts';
import type {InputRefusal} from '../../../api/tauri.ts';
import {still} from '../../ui/glide.ts';
import {Activity} from './activity.ts';
import {endLine, goDark, jolt, switchOver} from './ending.ts';
import {TerminalControls, type ControlSink} from '../../../prompt/terminal/controls.ts';
import {Output, strip} from './output.ts';
import {asOne, asOneRun, FirstPrompt, waitsAt} from './prompt-line.ts';
import {mirror, snapshot, snapshotIndexed, WriteBack} from './repo-copy.ts';
import {allSessions, forgetPrompt, keepPrompt, sessionIfAny, type Prompt, type Run, type TerminalSide} from './sessions.ts';
import {Consumption, type ConsumptionResult} from './consumption.ts';

// Independent shells for the two positions of a repo: in a browser, why's root (its BusyBox sh, and every other
// program of it) translated in a Worker; in the app, the same root on the
// machine. Sessions outlive page switches: the workbench re-attaches the same element. A
// session only shows output (output.ts); what is typed comes from the prompt box through
// send(). The repo in the shell is the repo: what the shell changes under
// /root/<repo> is written back through the store, and what is saved
// elsewhere (Forge, Git, why on the host… through the store) is put into the
// shell's copy (repo-copy.ts).

const browser = browserRoot();
const archive = browser.kind === 'archive' ? browser : null;
const RUNS = 50;
/** The terminal's size, as programs are told it. */
const COLS = 80, ROWS = 24;
/** termios bits the page reads keys by: signals from keys (ISIG), a line at a time (ICANON), Enter read as a line feed
 * (ICRNL); lines put out with a carriage return (OPOST and ONLCR). */
const ISIG = 1, ICANON = 2, ECHO = 8, NOFLSH = 0x80, IEXTEN = 0x8000, OPOST = 1, ONLCR = 4, ICRNL = 0x100;

/** What a key sends a terminal's program (`app`: the arrows as an application's, as it asked), or null for none. */
export function keyBytes(e: KeyboardEvent, app: boolean): string | null {
  const mod = 1 + (e.shiftKey ? 1 : 0) + (e.altKey ? 2 : 0) + (e.ctrlKey ? 4 : 0) + (e.metaKey ? 8 : 0);
  const csi = (final: string, n = '1') => (mod > 1 ? `\x1b[${n};${mod}${final}` : n === '1' && app && 'ABCDHF'.includes(final) ? `\x1bO${final}` : n === '1' ? `\x1b[${final}` : `\x1b[${n}${final}`);
  const tilde = (n: number) => (mod > 1 ? `\x1b[${n};${mod}~` : `\x1b[${n}~`);
  const named: Record<string, () => string> = {
    ArrowUp: () => csi('A'), ArrowDown: () => csi('B'), ArrowRight: () => csi('C'), ArrowLeft: () => csi('D'),
    Home: () => csi('H'), End: () => csi('F'), PageUp: () => tilde(5), PageDown: () => tilde(6), Insert: () => tilde(2), Delete: () => tilde(3),
    Enter: () => (e.altKey ? '\x1b\r' : '\r'), Tab: () => (e.shiftKey ? '\x1b[Z' : '\t'), Escape: () => '\x1b',
    Backspace: () => (e.ctrlKey ? '\x08' : e.altKey ? '\x1b\x7f' : '\x7f'),
    F1: () => '\x1bOP', F2: () => '\x1bOQ', F3: () => '\x1bOR', F4: () => '\x1bOS',
    F5: () => tilde(15), F6: () => tilde(17), F7: () => tilde(18), F8: () => tilde(19), F9: () => tilde(20), F10: () => tilde(21), F11: () => tilde(23), F12: () => tilde(24),
  };
  if (named[e.key]) return named[e.key]();
  if (e.key.length !== 1 || e.metaKey) return null;
  // Ctrl and a letter (or @ [ \ ] ^ _ and space): the control letter it stands for.
  if (e.ctrlKey && !e.altKey) {
    const c = e.key === ' ' ? 0 : e.key.toUpperCase().charCodeAt(0);
    if (c === 0 || (c >= 0x40 && c <= 0x5f)) return String.fromCharCode(c & 0x1f);
    if (e.key === '?') return '\x7f';
    return null;
  }
  return e.altKey ? `\x1b${e.key}` : e.key;
}

/** One line for where loading why is; nothing once it is ready. */
function loadWords(s: Stage): string {
  const of = (got: number, all: number) => (all ? `${bytes(got)} / ${bytes(all)}` : '');
  switch (s.at) {
    case 'fetch': return `${t('Loading why ({size})', {size: of(s.got, s.of)})}${s.quiet ? ` · ${t('Waiting for reply ({n}s)', {n: s.quiet})}` : ''}`;
    case 'retry': return `${t('{why}. Resuming download (attempt {n})', {why: s.why, n: s.attempt})}${s.got ? ` ${of(s.got, s.of)}` : ''}`;
    case 'prepare': return t('Preparing…');
    case 'ready': return t('Starting…');
    case 'failed': return '';
  }
}

/** How long starting takes before the Prompt says it is starting: a start that comes at once says nothing (said at
 * once, it was there a frame, and moved the line under it down and back). */
const STARTING_SAID = 600;

/** The person's time zone by its name, as the browser knows it: the root has every zone, so its clock reads as theirs. */
function zone(): string {
  try {
    const z = Intl.DateTimeFormat().resolvedOptions().timeZone;
    return /^[A-Za-z0-9_+-]+(\/[A-Za-z0-9_+-]+)*$/.test(z) ? z : 'UTC';
  } catch { return 'UTC'; }
}
/**
 * The box a page's Prompt runs in: the bundle ricebox writes for muk (ricebox/distribution/src/bundle.rs, the one writer
 * for every host, asked through the core: prompt/mod.rs), its shell and what it runs with said there, as for the
 * app's Prompts on the machine. What is
 * said here is what this host lends: the tree the Worker's kernel is given, whole and its own to write (the root is
 * `/` there, the repo's copy laid in it already); root as itself; the kernel's console by its name, which is the
 * page's screen (a colour xterm's: output.ts draws what one draws, vt.ts); the person's clock and language.
 */
const boxOf = (repo: string, more: [string, string][] = []) => core<Box>('prompt_bundle', {
  repo, shell: {bash: true, other: false, edits: false},
  lang: currentLang(), told: {term: 'xterm-256color', zone: zone(), more: [['COLORTERM', 'truecolor'], ...more]},
  lent: {root: '/', written: true, uid: 0, gid: 0, console: '/dev/pts/0'}, dir: BOX,
});
/** Prepare the next Worker. Only the earlier pinned root rehearses a shell and needs a spare box. */
async function readyNext(webroot: PreparedRoot) {
  if (!archive) return;
  try {
    const executionRoot = archive.root.execution;
    if (webroot.index.execution) executionRoot.readyWorker(webroot);
    else executionRoot.readyWorker(webroot, await boxOf(''));
  } catch { /* optional preparation; the actual start reports its own failure */ }
}

/**
 * What a browser's Prompt's Worker is told to start with: why, the repo's copy (`copy`), what was kept of why, and the
 * Agent's key, if one is kept on this device, under its maker's variable (`key`), as the app's Prompts have it. A
 * Worker readied ahead has the translator, canonical root and prepared executable keys already: only the rest goes.
 */
export function startMessage(repo: string, webroot: PreparedRoot, copy: Awaited<ReturnType<typeof snapshot>>,
                             kept: Awaited<ReturnType<ArchiveRoot['root']['keptNow']>>, box: Box, givenExecutables: Set<string> | null) {
  const cwd = `/root/${repo}`;
  if (!archive) throw new Error('Archive start is not available in this build');
  const executionRoot = archive.root.execution;
  const published = webroot.index.execution !== undefined;
  // A published Ready sent the entire fixed initial inventory for this generation.
  // Nothing can arrive late, so a resident Start does not even scan the resident keys.
  const executables = published && givenExecutables ? undefined :
    executionRoot.executablesNow(webroot).filter((e) => !givenExecutables?.has(e.key));
  return {
    type: 'start', profile: webroot.profile, generation: webroot.generation,
    // Prepared programs name captured canonical sources; only ordinary overlays carry bytes.
    ...(executables === undefined ? {} : {executables}),
    files: [...dotfiles.asFiles(), ...copy.files],
    dirs: copy.dirs,
    // The whole root around them: the same programs, files and links as the app's Prompt, each file read when a program first opens it.
    ...(givenExecutables ? {} : {translator: webroot.translator, root: {index: webroot.index, url: webroot.url}, muk: webroot.muk}),
    box,
    // It is a terminal, shown as a screen as wide as a box on the desk (80 columns) and 24 rows tall: a listing comes in
    // columns, and a whole-screen program (vi, less, top) has all of it.
    screen: true, cols: COLS, rows: ROWS,
    cwd,
    mirror: cwd,
    // Published programs only take prepared images from their index, not a Prompt's translation cache.
    ...(published ? {} : {kept}),
  };
}

/**
 * A repo's shell: started once it is written to (shown, it holds nothing), what it printed on its element, the lines
 * run in it, how it ended.
 */
export class Session implements Prompt {
  readonly element: HTMLElement;
  private out = new Output();
  private status: HTMLElement;
  private activity: Activity;
  private live = false;
  /** The prompt line put at the foot for a shell not yet started (a line the Agent ran, shown): its own takes its place. */
  private standIn = '';
  private worker: Worker | null = null;
  private detachWorker: (() => void) | null = null;
  private unwatchStarting: (() => void) | null = null;
  private readonly consumption = new Consumption();
  private consumptionBoundary: Promise<ConsumptionResult> | null = null;
  private repo: string;
  /** What was run here, newest last. */
  readonly runs: Run[] = [];
  // A completed Agent run can be mirrored into this history while the human shell still owns stdin.
  // Capture the actual shell command, never whichever history entry happened to be appended last.
  private activeRun?: Run;
  get commandPending(): boolean { return !this.ended && this.activeRun !== undefined; }
  private watchers = new Set<() => void>();
  /** Bytes it holds, as the worker or the host last said (in a browser: guest memory, translations, the translator and root files read). */
  memory = 0;
  /** Of `memory`, in a browser, what can go without stopping anything (Kernel.held's spare). */
  spare = 0;
  /** What the last Free gave back, in a browser. */
  freed: number | null = null;
  /** Processes it runs, where that is known (on the root). */
  processes = 0;
  /** On the root, still being prepared (.packages, .setup), as its record says: what it holds is what prepares it. */
  preparing = false;
  /** What it runs on: the distribution's root on this machine, or why through muk. */
  on: 'root' | 'why' | null = null;
  /** How the last stop went, on the root: what it held, and how long until none was left. */
  stopped: Stopped | null = null;
  private native: Awaited<ReturnType<typeof promptOpen>> | null = null;
  private nativeOpening: Promise<void> | null = null;
  private nativeClosing: Promise<void> | null = null;
  /** What the root's processes hold, read every 3 s while the page is in view. */
  private measuring: {stop(): void} | null = null;
  private readonly id = `shell:${Math.random().toString(36).slice(2)}`;
  /** why, in a browser, until the shell's first prompt line. */
  private webroot: PreparedRoot | null = null;
  /** The why it runs, in a browser. */
  private webrootOf: PreparedRoot | null = null;
  private unwatch: (() => void) | null = null;
  /** Prepared association identities, never conflated with overlay file paths. */
  private givenExecutables = new Set<string>();
  private unhear: (() => void) | null = null;
  private copy: WriteBack;
  /** Whether the shell has waited at a prompt line yet; what was sent before it did, held for it. */
  private first = new FirstPrompt();
  /** "Starting…", to be said if the shell has not said its first line by then. */
  private startingSaid = 0;
  private readonly controls = new TerminalControls();
  private shellSignals = false;
  private expectsShellSignals = false;
  private framedPrompt = false;
  private legacyPrompt: string | null = null;
  private readyLine: string | null = null;
  private promptText: string | null = null;
  private agentTurn: Promise<unknown> = Promise.resolve();
  private inputGeneration = 0;
  private readonly controlSink: ControlSink = {
    text: (s) => this.visible(s),
    status: (status) => {
      this.shellSignals = true;
      this.legacyPrompt = this.framedPrompt ? null : '';
      this.readyLine = null;
      const run = this.activeRun;
      if (!run) return;
      this.activeRun = undefined;
      run.status = status;
      run.ms = Date.now() - run.started;
      this.follow();
      if (this.native) { store.changedOutside(this.repo, this.id); void this.measure(); }
      this.tell();
    },
    prompt: (edge) => {
      this.shellSignals = this.framedPrompt = true;
      this.legacyPrompt = null;
      if (edge === 'start') { this.readyLine = null; this.promptText = ''; }
      else if (this.promptText !== null) {
        this.readyLine = this.promptText.split('\n').at(-1) ?? '';
        this.promptText = null;
        this.firstHeard(true);
        this.tell();
      }
    },
  };

  /** The prompt line last told to the watchers. */
  private toldLine = '';
  /** How the program in front has the terminal set, as the kernel says (worker.ts 'tty'). */
  private tty = {iflag: ICRNL, lflag: ISIG | ICANON | ECHO | IEXTEN, oflag: OPOST | ONLCR};
  /** Bytes the output decodes a piece at a time: a letter cut between pieces is read whole. */
  private decoder = new TextDecoder();

  private readonly side: TerminalSide | null;
  private warmed = false;

  constructor(repo: string, {clipboard = true, side = null}: {clipboard?: boolean; side?: TerminalSide | null} = {}) {
    this.repo = repo;
    // Only a person's Prompt may write the clipboard; agent output cannot.
    if (clipboard) this.controlSink.clipboard = text => { void navigator.clipboard?.writeText(text).catch(() => {}); };
    this.side = side;
    // Nothing to say until it is written to: that starts it.
    this.status = h('p', {class: 'muted small'});
    // A Prompt that ended says so in the language chosen since, as the rest of the page does.
    onLang(() => this.sayEnded());
    this.activity = new Activity({live: () => this.live, interrupt: () => this.interrupt(), restart: () => this.restart()});
    this.element = h('div', {class: 'term'}, this.status, this.out.element, this.activity.element);
    this.copy = new WriteBack(repo, this.id, (said) => { this.status.textContent = said; });
  }

  /** Whether it was started: written to, or begun being written to (box.ts). Shown alone, it is not. */
  get begun() { return this.#begun; }
  #begun = false;

  /** Started, once: what is written to it starts it, never its being shown. */
  begin() {
    if (this.#begun || this.ended) return;
    this.#begun = true;
    this.tell(); // Runtime can stop this owner before its native or guest handle is ready.
    this.sayStarting();
    void this.start();
  }

  /** Rehearse only once, and never begin a shell merely by revealing it. */
  warm() {
    if (!archive || this.warmed || this.begun || this.ended) return;
    const executionRoot = archive.root.execution;
    this.warmed = true;
    void rootHere().then(here => {
      if (!here.native && !this.begun && !this.ended)
        void executionRoot.load().then(webroot => { if (!this.begun && !this.ended) readyNext(webroot); }, () => {});
    }, () => {});
  }

  /** "Starting…" said, if the shell has not said its first line in STARTING_SAID. */
  private sayStarting() {
    clearTimeout(this.startingSaid);
    this.startingSaid = window.setTimeout(() => { if (!this.first.waited && !this.ended) this.status.textContent = t('Starting…'); }, STARTING_SAID);
  }

  /** Whether the program in front reads each key as it comes (vi, less, top): the box sends keys as they are pressed
   * (key, typeIn), and what it prints is shown on a terminal's whole screen. */
  get raw(): boolean { return this.live && !(this.tty.lflag & ICANON); }

  /** Whether what is typed is kept out of sight (ECHO put out: a password asked for, `stty -echo`): the box hides it,
   * and the line sent is neither shown nor kept among the runs. */
  get hushed(): boolean { return this.live && !this.raw && !(this.tty.lflag & ECHO); }

  /**
   * A key pressed while the program in front reads each key as it comes: sent as a terminal sends it (Ctrl-C, where
   * the terminal makes signals of keys, the signal). False for a key that sends nothing.
   */
  key(e: KeyboardEvent): boolean {
    if (!this.raw) return false;
    const isig = !!(this.tty.lflag & ISIG) && e.ctrlKey && !e.altKey && !e.metaKey;
    if (isig && (e.key === 'c' || e.key === 'C')) { this.signal(2); return true; }
    if (isig && (e.key === 'z' || e.key === 'Z')) { this.signal(20); return true; }
    if (isig && e.key === '\\') { this.signal(3); return true; }
    const bytes = keyBytes(e, this.out.appCursor);
    if (bytes === null) return false;
    this.typeIn(bytes === '\r' && this.tty.iflag & ICRNL ? '\n' : bytes);
    return true;
  }

  /** A partial Stop has already closed the host's input, even while Stop can still be retried. */
  private get inputClosed() { return this.ended || this.stopping || !!this.stopped?.left; }

  /** `text` given to the program in front as it is (a conversion confirmed, a paste: bracketed where it asked). */
  typeIn(text: string, pasted = false) {
    if (!this.live || this.inputClosed || !text) return;
    const said = pasted && this.out.bracketed ? `\x1b[200~${text}\x1b[201~` : text;
    if (this.native) { this.nativeInput(said); return; }
    const bytes = new TextEncoder().encode(said);
    this.worker?.postMessage({type: 'input', bytes}, [bytes.buffer]);
  }

  private inputNotice: {attempt: number; text: string} | null = null;
  private inputAttempt = 0;
  private nativeInput(text: string, refused?: (error: InputRefusal | undefined) => void) {
    const native = this.native!;
    const attempt = ++this.inputAttempt;
    void native.input(text).then(() => {
      const notice = this.inputNotice;
      if (this.native !== native || !notice || notice.attempt >= attempt) return;
      if (this.status.textContent === notice.text) this.status.textContent = '';
      this.inputNotice = null;
    }, (e: unknown) => {
      if (this.native !== native || this.nativeClosing) return;
      const r = e as Partial<InputRefusal> | null;
      const error = r && typeof r.kind === 'string' && typeof r.message === 'string' && typeof r.written === 'number'
        ? r as InputRefusal : undefined;
      const why = error?.message ?? errorText(e);
      const said = error?.written ? t('{why} (some input was already sent)', {why}) : why;
      this.inputNotice = {attempt, text: said};
      this.status.textContent = said;
      refused?.(error);
    });
  }

  /** Keys pressed on the page: its kernel waits for them to be still before work that would hold up the page (ricebox/distribution/runtime/worker.ts). */
  typing() { this.worker?.postMessage({type: 'typing'}); }

  /** `sig` to what runs in front (a key that makes a signal). */
  private signal(sig: number) {
    if (this.native) { void this.native.interrupt().catch(() => {}); return; }
    this.worker?.postMessage({type: 'interrupt', sig, ...this.flush()});
  }

  /**
   * A key that makes a signal flushes what was written and not yet shown, as a terminal's line discipline does (unless
   * the program set NOFLSH): what comes from the worker of an epoch before this one is dropped (ricebox/distribution/runtime/worker.ts), so ^C
   * stands where the run was cut, not under the megabyte a flood had on its way.
   */
  private flush(): {flush?: number} {
    if (this.tty.lflag & NOFLSH) return {};
    return {flush: ++this.epoch};
  }
  private epoch = 0;

  /** How the program in front now has the terminal set: reading each key, its screen is shown whole, and back. */
  private setTty(tio: {iflag: number; lflag: number; oflag: number}) {
    const was = this.raw, hushed = this.hushed;
    this.tty = {iflag: tio.iflag, lflag: tio.lflag, oflag: tio.oflag};
    this.out.keys(this.raw ? {cols: COLS, rows: ROWS, newline: !!(tio.oflag & OPOST) && !!(tio.oflag & ONLCR), reply: (text) => this.typeIn(text)} : null);
    // A whole-screen program waits for keys by its nature: nothing is said of it under its screen.
    this.element.classList.toggle('raw', this.raw);
    this.holding(this.raw);
    if (was !== this.raw || hushed !== this.hushed) this.tell();
  }

  /** Whether this Prompt holds what is translated ahead (a program in front reads each key as it comes: ahead.ts). */
  private held = false;
  private holding(on: boolean) {
    if (on === this.held) return;
    this.held = on;
    archive?.root.holdAhead(on);
  }

  /** The prompt line the shell waits at (`garden $ `), or nothing while a line runs or it is not running. */
  get promptLine(): string {
    if (!this.live || this.commandPending) return '';
    return this.shellSignals ? this.readyLine ?? '' : waitsAt(this.out.lastLine);
  }

  /** Hear when a run starts, grows or ends; returns how to stop. */
  watch(fn: () => void): () => void { this.watchers.add(fn); return () => this.watchers.delete(fn); }
  // Over a copy: a watcher may stop and start watching while it is told,
  // and a Set visits what is added during its iteration.
  private tell() {
    cancelAnimationFrame(this.telling);
    this.telling = 0;
    this.toldLine = this.promptLine;
    for (const fn of [...this.watchers]) fn();
  }

  /** How long until what was printed last has all come in, in ms: what comes after it (the prompt line) waits that long. */
  settlesIn(): number { return this.out.settlesIn(); }

  /**
   * `line` run here as a line typed is (the Agent's: it runs, and is seen, as the person's would), and what it printed
   * and its shell-reported exit status (OSC 133 D), independently of PS1. Without a completion marker,
   * return an unknown status only when the Prompt ends.
   */
  run(line: string): Promise<{output: string; status: number | null}> {
    const unknown = {output: '', status: null};
    if (this.inputClosed) return Promise.resolve(unknown);
    const generation = this.inputGeneration;
    const cancelled = () => this.ended || this.inputGeneration !== generation;
    this.begin();
    const turn = async () => {
      const typed = line.trim();
      if (!typed) return unknown;
      // An Agent submits shell commands, never input to the current program. Ordinary terminal input is
      // still sent by send/typeIn. Match this actual run, not a time and spelling shared by two requests.
      while (!cancelled() && !this.canStartCommand()) await this.when(() => cancelled() || this.canStartCommand());
      if (cancelled() || this.hushed || !this.write(typed, asOneRun)) return unknown;
      const run = this.activeRun;
      if (!run) return unknown;
      await this.when(() => run.ms !== null);
      return {output: run.output, status: run.status ?? null};
    };
    const result = this.agentTurn.then(turn);
    this.agentTurn = result.catch(() => {});
    return result;
  }

  private when(ready: () => boolean): Promise<void> {
    if (this.ended || ready()) return Promise.resolve();
    return new Promise(resolve => {
      const off = this.watch(() => { if (this.ended || ready()) { off(); resolve(); } });
    });
  }

  private canStartCommand(): boolean {
    // Native Ricebox mixes setup output into the stream before Bash starts. The
    // display's startup fallback is not a command boundary; even the first D
    // belongs to the first prompt, not to a command sent before it.
    return this.running && !this.commandPending &&
      (this.expectsShellSignals || this.shellSignals ? this.readyLine !== null : this.first.waited);
  }

  /** Type `text` into the shell, one line per line, starting it if it was not yet. False once it has ended. */
  send(text: string): boolean { return this.write(text, asOne); }

  private write(text: string, group: (s: string) => string): boolean {
    if (this.inputClosed) return false;
    this.begin();
    const lines = text.endsWith('\n') ? text : `${text}\n`;
    // Coming up, or up but the shell has not yet said the prompt line it waits at (a cold start is some seconds): the
    // line waits for it, then goes, drawn after that line as any run is (sent before it, it was drawn before the
    // prompt line, and what it printed read as the line run).
    if (!this.first.waited) { this.first.hold(lines); return true; }
    if (!this.live || (!this.worker && !this.native)) return false;
    // What ran before is the pane's (it lists every line run, and reads one pressed with all it printed): at its
    // prompt line the screen starts again from the line sent, as it does when it comes up. Input to a program still
    // running goes on under what that program said.
    // Sent at the prompt line, several lines go as one, run whole (prompt-line.ts asOne); what is shown and kept is
    // what was written. To a program still running, they go as they are, its input.
    const atPrompt = this.canStartCommand(), wire = atPrompt ? group(lines) : lines;
    const ready = this.readyLine, legacy = this.legacyPrompt;
    if (atPrompt) { this.readyLine = this.legacyPrompt = null; }
    // Put the line on its way before drawing it. Only a confirmed refusal before any
    // byte was sent lets us reuse the old prompt; a partial write is not a completed run.
    let run: Run | undefined;
    if (this.native) this.nativeInput(wire, error => {
      if (!run || this.activeRun !== run) return;
      run.ms = Date.now() - run.started;
      run.status = null;
      if (error?.written === 0 && (error.kind === 'full' || error.kind === 'tooLarge')) {
        this.activeRun = undefined;
        if (this.promptText === null && this.readyLine === null) { this.readyLine = ready; this.legacyPrompt = legacy; }
      }
      // Otherwise keep this command's place until a real shell completion or exit.
      // We no longer wait for its result, but cannot safely send a second Agent command.
      this.follow();
      this.tell();
    });
    else { const bytes = new TextEncoder().encode(wire); this.worker!.postMessage({type: 'input', bytes}, [bytes.buffer]); }
    if (atPrompt) this.out.fold();
    // Typed out of sight (a password): not shown, as a terminal echoes nothing, and never kept among the runs the pane
    // lists.
    if (!this.hushed) {
      this.out.sent(lines);
      if (atPrompt) {
        run = this.activeRun = {line: lines.trimEnd(), output: '', started: Date.now(), ms: null};
        this.runs.push(run);
        if (this.runs.length > RUNS) this.runs.shift();
      }
    }
    this.activity.inputWait = false;
    this.activity.sleepsUntil = 0;
    this.activity.heard = Date.now();
    this.follow();
    this.tell();
    return true;
  }


  /**
   * Put back into the box: up again, the screen starts at its prompt line (output.ts fold). What came before is the
   * pane's: it lists the lines run, and a line pressed there is read there with all it printed.
   */
  fold() { this.out.fold(); }

  /**
   * `line` shown run here, with what it printed and how it ended, as the Agent ran it in a Prompt of its own
   * (agentSessionFor): in the flow and among the runs as any line run, never run in this shell. The screen starts
   * again from it at its prompt line, as at a line sent.
   */
  shown(line: string, output: string, status: number | null) {
    const typed = line.trim(), ps = this.promptLine || `${this.repo} $ `;
    this.out.fold();
    if (!this.out.lastLine) this.out.print(ps);
    this.out.sent(`${typed}\n`);
    this.out.print(`${output}${output && !output.endsWith('\n') ? '\n' : ''}${ps}`);
    // A shell not yet started says its own first prompt line: this one, put there for it, makes way for it then.
    this.standIn = this.live ? '' : ps;
    this.runs.push({line: typed, output, started: Date.now(), ms: 0, status});
    if (this.runs.length > RUNS) this.runs.shift();
    this.tell();
  }

  /**
   * `head` and `words` said here on a line of their own (a TODO noted, an issue written, from the line one types at):
   * what the box did that is not the shell's, among what was run as it came, its head heavier. The prompt line the
   * shell waits at stands again after it; a line a program has under way is left as it is, the note under it.
   */
  noted(head: string, words: string) {
    const ps = this.promptLine || `${this.repo} $ `, at = this.out.lastLine;
    const line = `\x1b[1m${head}\x1b[22m ${words.replace(/\s+/g, ' ').trim()}\n`;
    if (at === ps && this.out.takeBack(ps)) this.out.print(line + ps);
    else this.out.print(`${at ? '\n' : ''}${line}`);
  }

  /** Visible bytes and shell controls take effect in wire order, even in one transport message. */
  private received(piece: string) { this.controls.feed(piece, this.controlSink); }

  private warmAfterPrompt() {
    // Its first prompt line: up. What the Prompts after it are given ahead of time (why's translation) comes a moment later, quietly,
    // so it takes nothing from the first line run.
    if (archive && this.webroot) {
      const {execution: executionRoot, hearAhead, translateAhead} = archive.root;
      const webroot = this.webroot;
      const worker = this.worker;
      this.webroot = null;
      setTimeout(() => {
        if (!worker || this.worker !== worker || this.webrootOf !== webroot) return;
        executionRoot.warm(webroot);
        // And this Prompt runs each of them from its next run on, as it is ready.
        const hot = executionRoot.hearLater((f) => {
          if (f.generation !== webroot.generation || this.givenExecutables.has(f.key) || this.worker !== worker || this.webrootOf !== webroot) return;
          this.givenExecutables.add(f.key);
          worker.postMessage({type: 'executables', generation: webroot.generation, executables: [f]});
          // Which programs it was given so, as its threads are said (data-threads).
          this.element.dataset.ahead = [this.element.dataset.ahead, f.path].filter(Boolean).join(' ');
        });
        // What this repo is likely to run next, translated by this browser while the person reads (ahead.ts): each one
        // kept is told to this Prompt's kernel, which reads it when it is first run rather than translating it then.
        const ahead = hearAhead((origin, url) => {
          if (this.worker === worker && this.webrootOf === webroot) worker.postMessage({type: 'kept', at: {[origin]: {main: url, more: null}}});
        });
        this.unhear = () => { hot(); ahead(); };
        void translateAhead(webroot, archive.aheadFor(webroot.index));
      }, 3000);
    }
  }

  private firstHeard(waits: boolean) {
    this.first.heard(waits, held => { if (this.live) this.send(held); }, () => this.tell());
    if (waits && this.webroot) this.warmAfterPrompt();
  }

  private visible(s: string) {
    clearTimeout(this.startingSaid);
    if (this.status.textContent === t('Starting…')) this.status.textContent = '';
    if (this.standIn) { this.out.takeBack(this.standIn); this.standIn = ''; }
    this.out.print(s);
    if (this.promptText !== null) this.promptText = (this.promptText + strip(s)).slice(-4096);
    // Older roots put D at the start of PS1, without A/B. D alone closes the run. Wait for the
    // following prompt text before the next automated command; framed roots require the actual B.
    if (this.legacyPrompt !== null) {
      this.legacyPrompt = (this.legacyPrompt + strip(s)).slice(-4096);
      const last = this.legacyPrompt.split('\n').at(-1) ?? '';
      if (last.trim()) this.readyLine = last;
    }
    const waits = this.shellSignals ? this.readyLine !== null : !!waitsAt(this.out.lastLine);
    if (!this.shellSignals || waits) this.firstHeard(waits);
    const run = this.activeRun;
    // Waiting at a prompt line it had not shown yet (its first, or after output of its own): watchers hear.
    if (!run || run.ms !== null) { if (this.promptLine !== this.toldLine) this.tell(); return; }
    if (!this.shellSignals || this.promptText === null) {
      run.output += strip(s);
      if (run.output.length > 100_000) run.output = run.output.slice(-80_000);
    }
    this.tellSoon();
  }

  /** Output taken in, said to the kernel once a frame: it lets what writes to the terminal go on only as fast as the
   * page takes it (worker.ts 'drained'), so a flood never piles up on its way here. */
  private drained(n: number) {
    this.taken += n;
    // Hidden, the page draws no frames and keeps only the last of what comes (output.ts): taken in as it comes, so a
    // build printing on in a tab behind goes on.
    if (document.hidden) { this.sayDrained(); return; }
    this.draining ||= requestAnimationFrame(() => this.sayDrained());
    // No frame drawn soon (the tab hidden meanwhile): said all the same.
    this.drainingLate ||= window.setTimeout(() => this.sayDrained(), 250);
  }
  private sayDrained() {
    cancelAnimationFrame(this.draining);
    clearTimeout(this.drainingLate);
    this.draining = this.drainingLate = 0;
    if (this.taken) this.worker?.postMessage({type: 'drained', n: this.taken});
    this.taken = 0;
  }
  private taken = 0;
  private draining = 0;
  private drainingLate = 0;

  /** Told on the next frame, once, however often asked before it. */
  private tellSoon() {
    this.telling ||= requestAnimationFrame(() => { this.telling = 0; this.tell(); });
  }
  private telling = 0;

  /** On the root, what the Prompt's processes hold, read from the host. */
  private async measure() {
    // Measured every 3 s: one not answered keeps the last figures until the next.
    const native = this.native;
    const h: Holding | null = await native?.held().catch(() => null) ?? null;
    if (!h || native !== this.native) return;
    this.memory = h.memory;
    this.processes = h.processes;
    this.preparing = h.preparing;
    this.tell();
  }

  private async start() {
    try {
      const here = await rootHere();
      if (this.ended) return;
      if (here.native) await this.startNative(); else await this.startWebroot();
    } catch (e) {
      if (this.ended) return;
      const why = errorText(e);
      this.end(() => t('Failed to start'), why);
    }
  }

  /**
   * In the app the Prompt is the distribution's root on this machine, and nothing else: why through muk is the
   * browser's (its build carries none). The first one fetches the root it runs on, as the browser's first fetches why,
   * the status saying how far it is (Runtime fetches it ahead, and chooses another).
   */
  private async startNative() {
    if (await this.startRoot() || this.ended) return;
    await rootFetch((got, of, retry) => {
      if (this.ended) return;
      this.status.textContent = retry ? t('{why}; resuming from breakpoint', {why: retry}) : t('Fetching {got} / {of}', {got: bytes(got), of: bytes(of)});
    });
    if (this.ended || await this.startRoot()) return;
    throw new Error(t('No root environment on device; install via Runtime'));
  }

  /** The distribution's root, on this machine's kernel (why open). */
  private async startRoot(): Promise<boolean> {
    const root = await rootStatus();
    if (!root?.current) return false;
    if (this.ended) return true;
    // Ricebox's shell announces its prompt. Other distributions may use
    // unframed sh, and retain the existing interactive fallback.
    this.expectsShellSignals = !root.current.distro;
    const open = this.openRoot();
    this.nativeOpening = open;
    try { await open; } finally { if (this.nativeOpening === open) this.nativeOpening = null; }
    return true;
  }

  private async openRoot() {
    const native = await promptOpen(this.repo, {
      output: (text) => {
        // Bytes buffered before the handle arrives cannot admit a shell already being cancelled.
        // Once owned, keep its genuine output tail until the exit event.
        if (!this.ended && (this.native || !this.stopping)) { this.activity.heard = Date.now(); this.received(text); }
      },
      exit: (ended) => { if (this.live && !this.nativeClosing) this.nativeExited(ended); },
    });
    if (native.exit) {
      if (!this.ended) this.nativeExited(native.exit);
      native.forget();
      return;
    }
    this.native = native;
    this.on = 'root';
    this.live = true;
    this.tell();
    this.status.textContent = '';
    void this.measure();
    this.measuring = every(3000, () => this.measure());
  }

  private nativeExited(ended: NativePromptExit) {
    const why = [ended.why, this.stopped?.left ? t('The Prompt has processes remaining') : ''].filter(Boolean).join('\n');
    this.end(() => t('Exited with code {code}', {code: ended.code}), why, true);
  }

  /** Bind messages and host errors before warming. A queued callback from an old Worker has no owner here. */
  private ownWorker(worker: Worker, failed = (error: Error) => this.end(() => t('Halted: {message}', {message: error.message})),
    receive = (data: MessageEvent['data']) => this.fromWorker(data)) {
    this.detachWorker?.();
    this.worker = worker;
    const hear = ({data}: MessageEvent) => { if (this.worker === worker && !this.ended) receive(data); };
    const host = watchRootWorkerFailure(worker, error => {
      if (this.worker === worker && !this.ended) failed(error);
    });
    worker.onmessage = hear;
    this.detachWorker = () => { host(); if (worker.onmessage === hear) worker.onmessage = null; };
  }

  /** In a browser: why's root in a Worker, given the repo's copy. */
  private async startWebroot() {
    this.on = 'why';
    if (browser.kind === 'indexed') return this.startPublishedWebroot(browser);
    if (browser.kind === 'system-console') throw new Error('This build only enables the Linux console in Runtime; no Forge guest is available.');
    const {rootWorker: promptWorker, execution: executionRoot, keptNow, watchLoad} = browser.root;
    // While why comes, the status says how far it is and what it is doing.
    // (Ready, it is starting: what loading said goes, and starting is said only if it takes a while, as a start at once
    // says nothing.)
    const unwatch = this.unwatchStarting = watchLoad((s) => {
      if (s.at !== 'ready') { this.status.textContent = loadWords(s); return; }
      this.status.textContent = '';
      this.sayStarting();
    });
    // Its Worker was readied while the Prompt was shown (readyPrompt), else it is made now, while why and the repo's copy
    // come, and starts the Workers its first threads run in: their scripts are loaded and run by the time it is given
    // what to run, rather than after.
    let ready = executionRoot.takeReady();
    let worker = ready?.worker ?? promptWorker();
    this.ownWorker(worker);
    if (!ready) worker.postMessage({type: 'warm'});
    const loading = executionRoot.load();
    const [webroot, copy, kept, box] = await Promise.all([loading, snapshot(this.repo), loading.then(keptNow).catch(() => null),
      // The Agent's key, if one is kept on this device, under its maker's variable, as the app's Prompts have it.
      agentUse(false).then((use) => boxOf(this.repo, use ? [[use.variable, use.key]] : []))]).finally(unwatch);
    if (this.unwatchStarting === unwatch) this.unwatchStarting = null;
    // Stopped while it came: it stays stopped.
    if (this.worker !== worker) return;
    if (ready && ready.generation !== webroot.generation) {
      // A rehearsed kernel belongs to exactly one release. Retirement closes admission;
      // it does not prove host shutdown or permit recycling its resources.
      this.detachWorker?.();
      this.detachWorker = null;
      const retired = await retireRootWorker(worker);
      if (retired.failures.length) this.retirementFailures.push(new AggregateError(retired.failures.map(f => f.error), 'Stale Worker retirement failed'));
      if (this.worker !== worker) return;
      ready = null;
      worker = promptWorker();
      this.ownWorker(worker);
      worker.postMessage({type: 'warm'});
    }
    this.webrootOf = webroot;
    const start = startMessage(this.repo, webroot, copy, kept, box, ready?.givenExecutables ?? null);
    worker.postMessage(start);
    this.givenExecutables = new Set([...(ready?.givenExecutables ?? []), ...(start.executables ?? []).map((e) => e.key)]);
    // What is saved elsewhere comes into the shell's copy.
    this.unwatch = mirror(this.repo, this.id, (m) => this.worker?.postMessage(m));
    // Running is the usual state and says nothing; only what is missing is said. Until the shell says its first
    // line (a cold start is some seconds), it is still starting, and says so: not an empty Prompt.
    if (copy.complete) this.sayStarting(); else this.status.textContent = t('Large files and binaries excluded');
    this.live = true;
    // Only roots without a published inventory learn and subscribe to more code after the first prompt.
    this.webroot = webroot.index.execution ? null : webroot;
    this.tell();
  }


  /** This profile has one admission owner and never retries through an archive. */
  private async startPublishedWebroot(root: IndexedRoot) {
    const worker = root.worker();
    const fail = (detail: string) => { if (this.worker === worker) this.end(() => t('Failed to start'), detail); };
    const stale = () => fail('The local repository changed while the Prompt was starting');
    let revision: RepoViewRevision | undefined, checking = false;
    // The seal reply can be in flight when another tab announces a commit. Veto it from
    // the announced paths, without waiting for the store to read and classify those files.
    const unwatchPaths = onPathsChanging((repo, paths) => {
      if (revision && repo === this.repo && paths.some(repoPath)) stale();
    });
    const unwatchChanges = onChange(c => {
      if (c.repo === this.repo && (c.what === 'repo' || (revision && repoPath(c.path)))) stale();
    });
    this.unwatch = () => { unwatchPaths(); unwatchChanges(); };
    this.ownWorker(worker, error => fail(errorText(error)), data => {
      if (this.worker !== worker) return;
      if (data.type !== 'foreground-prepared') { this.fromWorker(data); return; }
      const captured = revision, token = data.token;
      if (checking || !captured || typeof token !== 'string' || !token) return;
      checking = true;
      void localRepoRevisionIsCurrent(captured).then(current => {
        if (this.worker !== worker) return;
        if (!current) { stale(); return; }
        // The Core read seals the captured epoch; later changes use the existing live mirror.
        // Swap observers and send the one-use permit in one page turn. Puts on this channel cannot overtake it.
        this.unwatch?.();
        this.unwatch = mirror(this.repo, this.id, m => { if (this.worker === worker) worker.postMessage(m); });
        worker.postMessage({type: 'foreground-permit', token});
        this.live = true;
        this.tell();
      }).catch(error => fail(errorText(error)));
    });
    const [copy, box] = await Promise.all([snapshotIndexed(this.repo),
      agentUse(false).then(use => boxOf(this.repo, use ? [[use.variable, use.key]] : []))]);
    if (this.worker !== worker) return;
    revision = copy.revision;
    const cwd = `/root/${this.repo}`;
    worker.postMessage({type: 'activate', activation: root.activation, base: new URL(root.base, location.href).href,
      cwd, mirror: cwd, box, screen: true, cols: COLS, rows: ROWS, foregroundFence: true,
      files: [...dotfiles.asFiles(), ...copy.files], dirs: copy.dirs} satisfies ActivationStart);
    if (!copy.complete) this.status.textContent = t('Large files and binaries excluded');
  }

  /** What the Worker says. */
  private fromWorker(data: MessageEvent['data']) {
    this.activity.heard = Date.now();
    if (this.consumption.closed && (data.type === 'output' || data.type === 'changes' || data.type === 'output-boundary')) {
      this.end(() => t('Halted: {message}', {message: 'Data arrived after the final output boundary'}));
      return;
    }
    switch (data.type) {
      case 'output':
        // (Written before a key flushed it: taken in, not shown.)
        if ((data.epoch ?? 0) >= this.epoch) this.received(this.decoder.decode(data.bytes, {stream: true}));
        this.consumption.output(data.bytes.length, (data.epoch ?? 0) < this.epoch);
        this.drained(data.bytes.length);
        break;
      case 'tty': this.setTty(data); break;
      case 'changes': this.consumption.write(this.copy.write(data)); break;
      case 'output-boundary': this.consumptionBoundary = this.consumption.boundary(data.sentBytes); break;
      // Code its shell reached later, a program of the root it translated and the code that reached later, and what it
      // read of what was kept: kept for the Prompts after it, and counted as used.
      case 'more': if (archive && this.webrootOf) archive.root.execution.keepMore(this.webrootOf, data.path, data.from, data.more); break;
      case 'translated': if (archive && this.webrootOf) archive.root.keepTranslation(this.webrootOf, data.origin, data.wasm, data.segments); break;
      case 'reached': if (archive && this.webrootOf) archive.root.keepReached(this.webrootOf, data.origin, data.from, data.more); break;
      case 'used': archive?.root.usedKept(data.urls); break;
      // Where its threads run: each in a Worker of its own (the page is cross-origin isolated), or in turn in this one.
      case 'threads': this.element.dataset.threads = data.apart ? 'apart' : 'in-turn'; break;
      case 'freed':
        this.memory = data.after.total;
        this.spare = data.after.spare;
        this.freed = data.before.total - data.after.total;
        this.tell();
        break;
      case 'waiting': this.waiting(data); break;
      case 'exit': this.end(() => t('Exited with code {code}', {code: data.status >> 8}), '', true); break;
      case 'error': this.end(() => t('Halted: {message}', {message: data.message.split('\n')[0]})); break;
    }
  }

  /** The Worker paused: what it holds, and with a run still open, whether what runs reads what is typed or sleeps for a while. */
  private waiting(data: {memory?: number; held?: {spare: number}; for: string; ms: number}) {
    this.memory = data.memory ?? 0;
    this.spare = data.held?.spare ?? 0;
    const open = this.commandPending;
    // ('read': a program's kept translation is being read, and it goes on by itself once it is.)
    this.activity.inputWait = open && data.for === 'input';
    this.activity.sleepsUntil = open && data.for === 'time' ? Date.now() + data.ms : 0;
    this.follow();
    this.tell();
  }

  /**
   * In a browser, give back what the Prompt keeps for programs it ran
   * (their translations, the translator's memory, root files read) without
   * stopping it; programs run again are translated and read again.
   */
  free() { this.worker?.postMessage({type: 'free'}); }

  /** Whether it has ended (stopped, exited, or never started): only then does its switch start it again. */
  ended = false;

  /** Whether the shell is running (its worker or its root process exists). */
  get running() { return this.live && (this.worker !== null || this.native !== null); }

  /** Native retirement owns this slot, including the interval before prompt_open returns an id. */
  get stopping() { return !this.ended && this.nativeClosing !== null; }

  /**
   * Stop: the worker and every guest process in it end at once (terminate is
   * synchronous), so what they held is the browser engine's to free. Only
   * then does it say so, and the promise is kept once it has.
   */
  stop(): Promise<void> {
    if (this.nativeClosing) return this.nativeClosing;
    this.inputGeneration++; // Cancel outstanding submissions even if this Stop later has to be retried.
    this.first.discardInput();
    const opening = this.nativeOpening;
    if (!this.native && !opening) {
      if (this.stopped?.left) return Promise.reject(new Error(t('The Prompt has processes remaining')));
      if (!this.ended) this.end(() => t('Stopped'), '', true);
      return Promise.resolve();
    }
    const close = async () => {
      if (!this.native && opening) await opening;
      const n = this.native;
      // It may have exited naturally before its handle reached the renderer.
      if (!n) return;
      let s: Stopped;
      try { s = await n.close(); }
      catch (err) {
        // The registry can retire before a concurrent close, but only a delivered
        // terminal marker allows this caller to accept that the owner did exit.
        if (n.exit) return;
        throw err;
      }
      this.stopped = s;
      if (s.left) {
        this.status.textContent = tn('Stopping ({n} process remaining)', 'Stopping ({n} processes remaining)', s.left);
        this.tell();
        throw new Error(t('The Prompt has processes remaining'));
      }
      // IPC may acknowledge before queued output, or after the final event. Requester
      // and receiver rendezvous here, so neither loses the tail or ends the UI twice.
      const ended = await n.finished;
      if (this.ended || this.native !== n) return;
      this.end(() => {
        const back = s.before.memory ? t('Freed {size}', {size: bytes(s.before.memory)}) : '';
        return back ? t('Stopped (freed {back} · {ms} ms)', {back, ms: String(s.ms)}) : t('Stopped');
      }, ended.why, true);
    };
    const retirement = this.nativeClosing = close().finally(() => {
      this.nativeClosing = null;
      // If timeout/rejection and a real exit crossed, it was received while this job
      // owned finalization. Otherwise leave the listener and session for the later exit.
      if (this.native?.exit && !this.ended) this.nativeExited(this.native.exit);
      else if (!this.ended) this.tell();
    });
    this.tell();
    return retirement;
  }

  /** While a line runs, say what it is doing, once it has taken a moment (activity.ts). */
  private follow() { this.activity.follow(this.activeRun); }

  /** Ctrl-Z: what runs in front of the shell stops, a job the shell holds (fg, bg, jobs); false at the prompt line,
   * where nothing runs (the key is the box's then: its undo), and on a device, whose shell has no terminal to stop
   * from. */
  suspend(): boolean {
    if (!this.live || this.promptLine || this.native) return false;
    this.out.print('^Z');
    this.worker?.postMessage({type: 'interrupt', sig: 20, ...this.flush()});
    return true;
  }

  /** Ctrl-C: what runs in front of the shell ends, and the shell goes on. */
  interrupt() {
    if (!this.live) return;
    // Said where the run is cut, as a terminal says it; the screen jolts as it is cut, at once (it answers the hand).
    // Whatever runs in front, as a terminal echoes the key: a line sent while the one before still ran is read by the
    // shell only after it, its run here ended by the prompt line that came between, and what it runs is cut all the same.
    if (this.commandPending || !this.promptLine) {
      this.out.print('^C');
      this.activity.cut();
      jolt(this.element, this.out.element);
    }
    if (this.native) { void this.native.interrupt().catch(() => {}); return; }
    this.worker?.postMessage({type: 'interrupt', ...this.flush()});
    this.activity.inputWait = false;
    this.activity.sleepsUntil = 0;
  }

  /**
   * The end of what is typed (Ctrl-D on an empty line), as a terminal gives it: what reads it reads its end, once (cat
   * ends; at the prompt line, the shell, as a terminal's does), and reads on after it.
   */
  endOfInput() {
    if (!this.live || this.inputClosed) return;
    if (this.native) { this.nativeInput('\x04'); return; }
    // (Nothing to read, once: a read of no bytes, the end.)
    this.worker?.postMessage({type: 'input', bytes: new Uint8Array(0)});
  }

  /** At the prompt line, the screen cleared (Ctrl-L), the prompt line said again at its top, as a terminal's line
   * editor does; false while a line runs (the key is the program's then). */
  clearScreen(): boolean {
    const ps = this.promptLine;
    if (!ps) return false;
    this.out.print(`\x1b[H\x1b[2J${ps}`);
    return true;
  }

  /** At the prompt line, `line` written and let go (Ctrl-C), said cut and the prompt line again under it, as a
   * terminal's line editor does: nothing runs. False while a line runs (Ctrl-C interrupts it then). */
  abandon(line: string): boolean {
    const ps = this.promptLine;
    if (!ps) return false;
    this.out.sent(`${line}^C\n`);
    this.out.print(ps);
    return true;
  }

  /** Restart only this side; the other shell and its view are not replaced. */
  restart() {
    if (this.restarting) return;
    this.restarting = true;
    void this.stop().then(() => {
      if (!forgetPrompt(this.repo, this.side ?? 'agent', this)) return;
      const next = this.side ? sessionFor(this.repo, this.side) : agentSessionFor(this.repo);
      next.begin();
      switchOver(this.element, next.element, () => this.tell());
    }, (err) => { this.restarting = false; this.status.textContent = errorText(err); });
  }
  /** Started again: its own ending is not shown going dark, the new one comes at once. */
  private restarting = false;
  private retirementGeneration = 0;
  private readonly retirementFailures: unknown[] = [];

  /** What the ended Prompt says, drawn again in the language chosen meanwhile. */
  private said: (() => string) | null = null;
  /** Why it ended, when it did not start: the title of what it says. */
  private why = '';

  /**
   * Ended: what it says once ended (`message`; `why` it did not start, where it did not). `gone`: it ended as one
   * closes a terminal (exit, stopped), not by failing: whatever shows it hears so ('term-gone', bubbling from its
   * element: a desk takes its box off, to be opened again from the band), unless it is being started again.
   */
  private end(message: () => string, why = '', gone = false) {
    const generation = ++this.retirementGeneration;
    this.ended = true;
    this.holding(false);
    this.said = message;
    this.why = why;
    this.activity.end();
    clearTimeout(this.startingSaid);
    this.unwatchStarting?.();
    this.unwatchStarting = null;
    this.unwatch?.();
    this.unwatch = null;
    this.unhear?.();
    this.unhear = null;
    const worker = this.worker;
    this.worker = null; // No more input/hot updates, including during retirement callbacks.
    this.detachWorker?.();
    this.detachWorker = null;
    if (worker) {
      void retireRootWorker(worker).then(result => {
        if (!result.failures.length) return;
        const failure = new AggregateError(result.failures.map(f => f.error), 'Worker retirement failed');
        this.retirementFailures.push(failure);
        if (generation !== this.retirementGeneration || this.restarting) return;
        const detail = result.failures.map(({phase, error}) => `${phase}: ${errorText(error)}`).join('; ');
        this.why = [this.why, detail].filter(Boolean).join('\n');
        this.sayEnded(false);
      });
    }
    if (this.consumptionBoundary) void this.consumptionBoundary.then(result => {
      if (generation !== this.retirementGeneration || this.restarting) return;
      if (result.prefixReceived && result.storeAccepted) return;
      const detail = !result.prefixReceived ? 'Final output prefix was not received completely' : 'Repository writeback did not complete successfully';
      this.why = [this.why, detail].filter(Boolean).join('\n');
      this.sayEnded(false);
    });
    this.measuring?.stop();
    this.measuring = null;
    this.native?.forget();
    this.native = null;
    this.inputNotice = null;
    this.live = false;
    this.memory = 0;
    this.processes = 0;
    this.preparing = false;
    this.tell();
    this.sayEnded(true);
    if (gone && !this.restarting) this.element.dispatchEvent(new CustomEvent('term-gone', {bubbles: true}));
  }

  /** What it says once ended; `now` as it ends, which is seen: the switch goes over to off, and the screen goes dark. */
  private sayEnded(now = false) {
    if (!this.ended || !this.said) return;
    const {line, power} = endLine(this.said(), this.why, () => this.restart());
    this.element.classList.add('ended');
    this.status.replaceChildren();
    this.out.ended(line);
    // Its prompt line goes with it on a desk (forge-desk.css): the keys there go to its switch.
    if (now && this.element.closest('.desk-term')?.contains(document.activeElement)) power.focus({preventScroll: true});
    if (!now || this.restarting || still()) return;
    goDark(power, this.out.element);
  }
}

/** Keys pressed anywhere on the page: every Prompt hears of it, at most every so often (Session.typing). */
let typedAt = 0;
if (typeof addEventListener === 'function') addEventListener('keydown', () => {
  const now = performance.now();
  if (now - typedAt < 400) return;
  typedAt = now;
  for (const [, s] of allSessions()) if (s instanceof Session) s.typing();
}, {capture: true, passive: true});

/** The repo's session, made if it has none (made, it is not started: writing to it starts it). */
export function sessionFor(repo: string, side: TerminalSide = 'left'): Session {
  const s = sessionIfAny(repo, side);
  if (s instanceof Session) return s;
  const made = new Session(repo, {side});
  keepPrompt(repo, side, made);
  return made;
}

/** Its command runs separately from either visible Prompt. Ownership is shared with Runtime
 * and repo maintenance, but the Agent still cannot write the user's clipboard. */
export function agentSessionFor(repo: string): Session {
  const existing = sessionIfAny(repo, 'agent');
  if (existing instanceof Session && (!existing.ended || existing.stopped?.left)) return existing;
  const session = new Session(repo, {clipboard:false});
  keepPrompt(repo, 'agent', session);
  return session;
}

/**
 * The repo's Prompt as it is shown, its session made if it has none. Shown, it is not started; what it will run (why,
 * in a browser) is read ahead meanwhile, and a Worker readied with it (readyPrompt), so the first line written waits
 * for neither, and holds no repo.
 */
export function terminalFor(repo: string, side: TerminalSide = 'left'): HTMLElement {
  const session = sessionFor(repo, side);
  session.warm();
  return session.element;
}
