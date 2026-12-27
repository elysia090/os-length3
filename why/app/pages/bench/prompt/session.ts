import {agentUse} from '../../../../device/agent-key.ts';
import {errorText} from '../../../../api/errors.ts';
import {rootHere, type Stopped} from '../../../../api/host.ts';
import type {InputRefusal} from '../../../../api/tauri.ts';
import {TerminalControls, type ControlSink} from '../../../../prompt/shell/controls.ts';
import {GuestShell, readyGuest} from '../../../../prompt/shell/guest.ts';
import {ECHO, ICANON, ICRNL, keyBytes, keySignal, ONLCR, OPOST, USUAL, type Modes} from '../../../../prompt/shell/keys.ts';
import {asOne, asOneRun} from '../../../../prompt/shell/line.ts';
import {NativeShell} from '../../../../prompt/shell/native.ts';
import {Plain} from '../../../../prompt/shell/plain.ts';
import {FirstPrompt, PromptState, waitsAt} from '../../../../prompt/shell/prompt.ts';
import {HOLDS_NOTHING, SCREEN, type End, type Holds, type Shell, type ShellEvents} from '../../../../prompt/shell/shell.ts';
import {bytes} from '../../../../text/format.ts';
import {onLang, t} from '../../../../text/i18n.ts';
import {h} from '../../../ui/dom.ts';
import {still} from '../../../ui/glide.ts';
import {Activity} from './activity.ts';
import {endLine, goDark, jolt, switchOver} from './ending.ts';
import {Output} from './output.ts';
import {allSessions, forgetPrompt, keepPrompt, sessionIfAny, type Prompt, type Run, type TerminalSide} from './sessions.ts';

// A repo's Prompt on the page: what its shell printed (output.ts), the lines run in it and how it ended. The shell
// itself is on this machine or in the page (why/prompt/shell); what is typed comes from the prompt box through send().
// Sessions outlive page switches: the workbench re-attaches the same element.

const RUNS = 50;
/** How long starting takes before the Prompt says it is starting: a start that comes at once says nothing (said at
 * once, it was there a frame, and moved the line under it down and back). */
const STARTING_SAID = 600;

/** What a Prompt that ended says of it. */
function endWords(end: End): string {
  switch (end.how) {
    case 'exit': return t('Exited with code {code}', {code: end.code});
    case 'halt': return t('Halted: {message}', {message: end.why});
    case 'start': return t('Failed to start');
    case 'stop': {
      const held = end.stopped?.before.memory;
      return held ? t('Stopped (freed {back} · {ms} ms)', {back: t('Freed {size}', {size: bytes(held)}), ms: String(end.stopped!.ms)}) : t('Stopped');
    }
  }
}
// A Prompt that ended says so in the language chosen since, as the rest of the page does.
onLang(() => { for (const [, prompt] of allSessions()) if (prompt instanceof Session) prompt.sayEnded(); });

/**
 * A repo's shell: started once it is written to (shown, it holds nothing), what it printed on its element, the lines
 * run in it, how it ended.
 */
export class Session implements Prompt {
  readonly element: HTMLElement;
  private readonly out = new Output();
  private readonly status: HTMLElement;
  private readonly activity: Activity;
  /** The prompt line put at the foot for a shell not yet started (a line the Agent ran, shown): its own takes its place. */
  private standIn = '';
  /** Where it runs, once that is known; kept after its end, which is what it says of itself. */
  private shell: Shell | null = null;
  private readonly repo: string;
  private readonly side: TerminalSide | null;
  private readonly id = `shell:${Math.random().toString(36).slice(2)}`;
  /** What was run here, newest last. */
  readonly runs: Run[] = [];
  // A completed Agent run can be mirrored into this history while the human shell still owns stdin.
  // Capture the actual shell command, never whichever history entry happened to be appended last.
  private activeRun?: Run;
  get commandPending(): boolean { return !this.ended && this.activeRun !== undefined; }
  private readonly watchers = new Set<() => void>();

  private get holds(): Holds { return this.shell?.holds ?? HOLDS_NOTHING; }
  get memory() { return this.holds.memory; }
  get spare() { return this.holds.spare; }
  get freed() { return this.holds.freed; }
  get processes() { return this.holds.processes; }
  get preparing() { return this.holds.preparing; }
  get on() { return this.shell?.on ?? null; }
  get stopped(): Stopped | null { return this.shell?.stopped ?? null; }

  /** Whether the shell has waited at a prompt line yet; what was sent before it did, held for it. */
  private readonly first = new FirstPrompt();
  /** "Starting…", to be said if the shell has not said its first line by then. */
  private startingSaid = 0;
  private readonly prompt = new PromptState();
  private readonly plain = new Plain();
  private agentTurn: Promise<unknown> = Promise.resolve();
  /** Kept once what the last line run changed is in the repo. */
  private saved: Promise<void> = Promise.resolve();
  private inputGeneration = 0;
  private readonly controls = new TerminalControls();
  private readonly controlSink: ControlSink = {
    text: (s) => this.visible(s),
    status: (status) => {
      this.wrote(this.plain.end());
      this.prompt.ended();
      const run = this.activeRun;
      if (!run) return;
      this.activeRun = undefined;
      run.status = status;
      run.ms = Date.now() - run.started;
      this.saved = this.shell?.lineEnded() ?? this.saved;
      this.follow();
      this.tell();
    },
    prompt: (edge) => {
      this.wrote(this.plain.end());
      if (this.prompt.edge(edge)) { this.firstHeard(true); this.tell(); }
    },
  };
  /** The prompt line last told to the watchers. */
  private toldLine = '';
  private warmed = false;

  constructor(repo: string, {clipboard = true, side = null}: {clipboard?: boolean; side?: TerminalSide | null} = {}) {
    this.repo = repo;
    // Only a person's Prompt may write the clipboard; agent output cannot.
    if (clipboard) this.controlSink.clipboard = text => { void navigator.clipboard?.writeText(text).catch(() => {}); };
    this.side = side;
    // Nothing to say until it is written to: that starts it.
    this.status = h('p', {class: 'muted small'});
    this.activity = new Activity({live: () => this.running, interrupt: () => this.interrupt(), restart: () => this.restart()});
    this.element = h('div', {class: 'term'}, this.status, this.out.element, this.activity.element);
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

  /** A machine readied while the Prompt is only shown, once; this never begins a shell. */
  warm() {
    if (this.warmed || this.begun || this.ended) return;
    this.warmed = true;
    readyGuest(() => !this.begun && !this.ended);
  }

  private async start() {
    try {
      const native = (await rootHere()).native;
      if (this.ended) return;
      // The Agent's key, if one is kept on this device, goes under its maker's variable, as the app's Prompts have it.
      this.shell = native ? new NativeShell(this.repo, this.id, this.events)
        : new GuestShell(this.repo, this.id, this.events, async () => { const use = await agentUse(false); return use ? [[use.variable, use.key]] : []; });
      this.tell();
      await this.shell.start();
    } catch (error) { this.end({how: 'start', why: errorText(error)}); }
  }

  private readonly events: ShellEvents = {
    starting: (said) => { this.status.textContent = said ?? ''; if (said === null) this.sayStarting(); },
    started: (note) => {
      this.status.textContent = note ?? '';
      if (!note) this.sayStarting();
      this.tell();
    },
    output: (text) => { this.activity.heard = Date.now(); this.controls.feed(text, this.controlSink); },
    modes: (modes) => { this.activity.heard = Date.now(); this.setTty(modes); },
    waits: (why, milliseconds) => {
      const open = this.commandPending;
      this.activity.heard = Date.now();
      this.activity.inputWait = open && why === 'input';
      this.activity.sleepsUntil = open && why === 'time' ? Date.now() + milliseconds : 0;
      this.follow();
      this.tell();
    },
    changed: () => this.tell(),
    said: (text) => { this.status.textContent = text; },
    ended: (end, late) => this.end(end, late),
  };

  /** "Starting…" said, if the shell has not said its first line in STARTING_SAID. */
  private sayStarting() {
    clearTimeout(this.startingSaid);
    this.startingSaid = window.setTimeout(() => { if (!this.first.waited && !this.ended) this.status.textContent = t('Starting…'); }, STARTING_SAID);
  }

  /** Whether the program in front reads each key as it comes (vi, less, top): the box sends keys as they are pressed
   * (key, typeIn), and what it prints is shown on a terminal's whole screen. */
  get raw(): boolean { return this.running && !(this.modes.lflag & ICANON); }
  private get modes(): Modes { return this.shell?.modes ?? USUAL; }

  /** Whether what is typed is kept out of sight (ECHO put out: a password asked for, `stty -echo`): the box hides it,
   * and the line sent is neither shown nor kept among the runs. */
  get hushed(): boolean { return this.running && !this.raw && !(this.modes.lflag & ECHO); }

  /**
   * A key pressed while the program in front reads each key as it comes: sent as a terminal sends it (Ctrl-C, where
   * the terminal makes signals of keys, the signal). False for a key that sends nothing.
   */
  key(e: KeyboardEvent): boolean {
    if (!this.raw) return false;
    const signal = keySignal(e, this.modes);
    if (signal !== null) { this.shell!.signal(signal); return true; }
    const bytes = keyBytes(e, this.out.appCursor);
    if (bytes === null) return false;
    this.typeIn(bytes === '\r' && this.modes.iflag & ICRNL ? '\n' : bytes);
    return true;
  }

  /** A partial Stop has already closed the host's input, even while Stop can still be retried. */
  private get inputClosed() { return this.ended || this.stopping || !!this.stopped?.left; }

  /** `text` given to the program in front as it is (a conversion confirmed, a paste: bracketed where it asked). */
  typeIn(text: string, pasted = false) {
    if (!this.running || this.inputClosed || !text) return;
    this.input(pasted && this.out.bracketed ? `\x1b[200~${text}\x1b[201~` : text);
  }

  private inputNotice: {attempt: number; text: string} | null = null;
  private inputAttempt = 0;
  /** `text` to the shell; one refused says why, until a later one is taken. */
  private input(text: string, refused?: (error: InputRefusal | undefined) => void) {
    const attempt = ++this.inputAttempt;
    void this.shell!.input(text).then(() => {
      const notice = this.inputNotice;
      if (this.ended || !notice || notice.attempt >= attempt) return;
      if (this.status.textContent === notice.text) this.status.textContent = '';
      this.inputNotice = null;
    }, (e: unknown) => {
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

  /** How the program in front now has the terminal set: reading each key, its screen is shown whole, and back. */
  private setTty({oflag}: Modes) {
    this.out.keys(this.raw ? {...SCREEN, newline: !!(oflag & OPOST) && !!(oflag & ONLCR), reply: (text) => this.typeIn(text)} : null);
    // A whole-screen program waits for keys by its nature: nothing is said of it under its screen.
    this.element.classList.toggle('raw', this.raw);
    const set = `${this.raw} ${this.hushed}`;
    if (set !== this.toldSet) { this.toldSet = set; this.tell(); }
  }
  private toldSet = 'false false';

  /** The prompt line the shell waits at (`garden $ `), or nothing while a line runs or it is not running. */
  get promptLine(): string {
    if (!this.running || this.commandPending) return '';
    return this.prompt.reports ? this.prompt.ready ?? '' : waitsAt(this.out.lastLine);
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
      // What it changed can be read in the repo now.
      await this.saved;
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
      (this.shell!.framed || this.prompt.reports ? this.prompt.ready !== null : this.first.waited);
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
    if (!this.running) return false;
    // What ran before is the pane's (it lists every line run, and reads one pressed with all it printed): at its
    // prompt line the screen starts again from the line sent, as it does when it comes up. Input to a program still
    // running goes on under what that program said.
    // Sent at the prompt line, several lines go as one, run whole (line.ts asOne); what is shown and kept is
    // what was written. To a program still running, they go as they are, its input.
    const atPrompt = this.canStartCommand(), wire = atPrompt ? group(lines) : lines;
    const unsent = atPrompt ? this.prompt.sent() : null;
    // Put the line on its way before drawing it. Only a confirmed refusal before any
    // byte was sent lets us reuse the old prompt; a partial write is not a completed run.
    let run: Run | undefined;
    this.input(wire, error => {
      if (!run || this.activeRun !== run) return;
      run.ms = Date.now() - run.started;
      run.status = null;
      if (error?.written === 0 && (error.kind === 'full' || error.kind === 'tooLarge')) {
        this.activeRun = undefined;
        unsent?.();
      }
      // Otherwise keep this command's place until a real shell completion or exit.
      // We no longer wait for its result, but cannot safely send a second Agent command.
      this.follow();
      this.tell();
    });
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
    this.standIn = this.running ? '' : ps;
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

  private firstHeard(waits: boolean) {
    this.first.heard(waits, held => { if (this.running) this.send(held); }, () => this.tell());
  }

  private visible(s: string) {
    clearTimeout(this.startingSaid);
    if (this.status.textContent === t('Starting…')) this.status.textContent = '';
    if (this.standIn) { this.out.takeBack(this.standIn); this.standIn = ''; }
    this.out.print(s);
    this.wrote(this.plain.feed(s));
    const waits = this.prompt.reports ? this.prompt.ready !== null : !!waitsAt(this.out.lastLine);
    if (!this.prompt.reports || waits) this.firstHeard(waits);
    // Waiting at a prompt line it had not shown yet (its first, or after output of its own): watchers hear.
    if (this.activeRun?.ms === null) this.tellSoon();
    else if (this.promptLine !== this.toldLine) this.tell();
  }
  /** Plain text of the shell's: its prompt line's, or the run's. */
  private wrote(text: string) {
    if (!text) return;
    this.prompt.wrote(text);
    const run = this.activeRun;
    if (!run || run.ms !== null || this.prompt.writing) return;
    run.output += text;
    if (run.output.length > 100_000) run.output = run.output.slice(-80_000);
  }

  /** Told on the next frame, once, however often asked before it. */
  private tellSoon() {
    this.telling ||= requestAnimationFrame(() => { this.telling = 0; this.tell(); });
  }
  private telling = 0;

  /** Give back the root files kept in case they are read again. */
  free() { this.shell?.free(); }

  /** Whether it has ended (stopped, exited, or never started): only then does its switch start it again. */
  ended = false;

  /** Whether the shell is there to take input. */
  get running() { return !this.ended && !!this.shell?.live; }

  get stopping() { return !this.ended && !!this.shell?.stopping; }

  /** Kept once it has ended, and says so then; refused while processes of it remain. */
  stop(): Promise<void> {
    if (this.stopping) return this.shell!.stop();
    this.inputGeneration++; // Cancel outstanding submissions even if this Stop later has to be retried.
    this.first.discardInput();
    if (this.shell) return this.shell.stop();
    this.end({how: 'stop'});
    return Promise.resolve();
  }

  /** While a line runs, say what it is doing, once it has taken a moment (activity.ts). */
  private follow() { this.activity.follow(this.activeRun); }

  /** Ctrl-Z: what runs in front of the shell stops, a job the shell holds (fg, bg, jobs); false at the prompt line,
   * where nothing runs (the key is the box's then: its undo), and on a device, whose shell has no terminal to stop
   * from. */
  suspend(): boolean {
    if (!this.running || this.promptLine || !this.shell!.signal(20)) return false;
    this.out.print('^Z');
    return true;
  }

  /** Ctrl-C: what runs in front of the shell ends, and the shell goes on. */
  interrupt() {
    if (!this.running) return;
    // Said where the run is cut, as a terminal says it; the screen jolts as it is cut, at once (it answers the hand).
    // Whatever runs in front, as a terminal echoes the key: a line sent while the one before still ran is read by the
    // shell only after it, its run here ended by the prompt line that came between, and what it runs is cut all the same.
    if (this.commandPending || !this.promptLine) {
      this.out.print('^C');
      this.activity.cut();
      jolt(this.element, this.out.element);
    }
    this.shell!.signal(2);
    this.activity.inputWait = false;
    this.activity.sleepsUntil = 0;
  }

  /**
   * The end of what is typed (Ctrl-D on an empty line), as a terminal gives it: what reads it reads its end, once (cat
   * ends; at the prompt line, the shell, as a terminal's does), and reads on after it.
   */
  endOfInput() {
    if (this.running && !this.inputClosed) this.shell!.endOfInput();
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
  /** How it ended, said again in the language chosen meanwhile. */
  private how: End | null = null;
  /** What turned out missing after its end. */
  private missing = '';

  /** Ended as one closes a terminal (exit, stopped), not by failing, whatever shows it hears so ('term-gone', bubbling
   * from its element: a desk takes its box off, to be opened again from the band), unless it is being started again. */
  private end(end: End, late?: Promise<string | null>) {
    if (this.ended) return;
    this.ended = true;
    this.how = end;
    this.activity.end();
    clearTimeout(this.startingSaid);
    this.inputNotice = null;
    void late?.then(missing => { if (missing && !this.restarting) { this.missing = missing; this.sayEnded(); } });
    this.tell();
    this.sayEnded(true);
    if ((end.how === 'exit' || end.how === 'stop') && !this.restarting) this.element.dispatchEvent(new CustomEvent('term-gone', {bubbles: true}));
  }

  /** What it says once ended; `now` as it ends, which is seen: the switch goes over to off, and the screen goes dark. */
  sayEnded(now = false) {
    if (!this.how) return;
    const why = this.how.how === 'halt' ? '' : this.how.why ?? '';
    const {line, power} = endLine(endWords(this.how), [why, this.missing].filter(Boolean).join('\n'), () => this.restart());
    this.element.classList.add('ended');
    this.status.replaceChildren();
    this.out.ended(line);
    // Its prompt line goes with it on a desk (forge-desk.css): the keys there go to its switch.
    if (now && this.element.closest('.desk-term')?.contains(document.activeElement)) power.focus({preventScroll: true});
    if (!now || this.restarting || still()) return;
    goDark(power, this.out.element);
  }
}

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
 * The repo's Prompt as it is shown, its session made if it has none. Shown, it is not started; in a browser its root is
 * fetched and a machine started meanwhile, so the first line written waits for neither.
 */
export function terminalFor(repo: string, side: TerminalSide = 'left'): HTMLElement {
  const session = sessionFor(repo, side);
  session.warm();
  return session.element;
}
