// A repo's shell on this machine: the distribution's root through the desktop's host (why open).
import {promptOpen, rootFetch, rootStatus, type NativePromptExit, type Stopped} from '../../api/host.ts';
import {errorText} from '../../api/errors.ts';
import {every} from '../../api/runs.ts';
import {store} from '../../repo/repos.ts';
import {bytes} from '../../text/format.ts';
import {t, tn} from '../../text/i18n.ts';
import {USUAL} from './keys.ts';
import {HOLDS_NOTHING, type End, type Holds, type Shell, type ShellEvents} from './shell.ts';

type Handle = Awaited<ReturnType<typeof promptOpen>>;
const MEASURE_MS = 3000;

export class NativeShell implements Shell {
  readonly on = 'root';
  readonly modes = USUAL;
  holds: Holds = HOLDS_NOTHING;
  stopped: Stopped | null = null;
  framed = false;
  #handle: Handle | null = null;
  #opening: Promise<void> | null = null;
  #closing: Promise<void> | null = null;
  #ended = false;
  #measuring: {stop(): void} | null = null;
  readonly #repo: string;
  readonly #by: string;
  readonly #tell: ShellEvents;

  constructor(repo: string, by: string, tell: ShellEvents) { this.#repo = repo; this.#by = by; this.#tell = tell; }

  get live() { return !this.#ended && !!this.#handle; }
  get stopping() { return !this.#ended && !!this.#closing; }

  /** The first one fetches the root it runs on, as a browser's first does (Runtime fetches it ahead, and chooses
   * another). */
  start(): Promise<void> { return this.#start().catch(error => this.#end({how: 'start', why: errorText(error)})); }
  async #start(): Promise<void> {
    if (await this.#open() || this.#ended) return;
    await rootFetch((got, of, retry) => {
      if (!this.#ended) this.#tell.starting(retry ? t('{why}; resuming from breakpoint', {why: retry}) : t('Fetching {got} / {of}', {got: bytes(got), of: bytes(of)}));
    });
    if (this.#ended || await this.#open()) return;
    throw new Error(t('No root environment on device; install via Runtime'));
  }

  /** False where there is no root here. */
  async #open(): Promise<boolean> {
    const root = await rootStatus();
    if (!root?.current) return false;
    if (this.#ended) return true;
    // Ricebox's shell announces its prompt. Other distributions may use an sh that does not.
    this.framed = !root.current.distro;
    const opening = this.#opening = this.#own();
    try { await opening; } finally { this.#opening = null; }
    return true;
  }

  async #own(): Promise<void> {
    const handle = await promptOpen(this.#repo, {
      // What was printed before the handle came says nothing about a shell already being stopped. Once it is owned,
      // all of it is heard until its exit.
      output: text => { if (!this.#ended && (this.#handle || !this.#closing)) this.#tell.output(text); },
      exit: ended => { if (this.#handle && !this.#closing) this.#exited(ended); },
    });
    this.#handle = handle;
    if (handle.exit) { this.#exited(handle.exit); return; }
    this.#tell.started();
    void this.#measure();
    this.#measuring = every(MEASURE_MS, () => this.#measure());
  }

  /** What its processes hold, read from the host. One not answered keeps the last figures until the next. */
  async #measure(): Promise<void> {
    const held = await this.#handle?.held().catch(() => null) ?? null;
    if (!held || this.#ended) return;
    this.holds = {...HOLDS_NOTHING, memory: held.memory, processes: held.processes, preparing: held.preparing};
    this.#tell.changed();
  }

  async input(text: string): Promise<void> {
    const handle = this.#handle!;
    try { await handle.input(text); }
    // Refused by a shell that ended or is being stopped: its end says so.
    catch (error) { if (!this.#ended && !this.#closing) throw error; }
  }
  endOfInput() { void this.input('\x04').catch(() => {}); }
  signal(number: number): boolean {
    if (number !== 2) return false;
    void this.#handle?.interrupt().catch(() => {});
    return true;
  }
  async lineEnded(): Promise<void> { store.changedOutside(this.#repo, this.#by); void this.#measure(); }
  free() {}

  stop(): Promise<void> {
    if (this.#closing) return this.#closing;
    const opening = this.#opening;
    if (!this.#handle && !opening) {
      if (this.stopped?.left) return Promise.reject(remain());
      this.#end({how: 'stop'});
      return Promise.resolve();
    }
    const closing = this.#closing = this.#close(opening).finally(() => {
      this.#closing = null;
      // An exit that crossed a refusal or a time out was heard while this was under way.
      const exit = this.#handle?.exit;
      if (exit) this.#exited(exit);
      else if (!this.#ended) this.#tell.changed();
    });
    this.#tell.changed();
    return closing;
  }
  async #close(opening: Promise<void> | null): Promise<void> {
    // A stop while its id is in flight reaches that same shell.
    if (!this.#handle && opening) await opening;
    const handle = this.#handle;
    if (!handle || this.#ended) return;
    let stopped: Stopped;
    try { stopped = await handle.close(); }
    catch (error) {
      // The host may have let go of it before this; only an exit that was heard says that it did end.
      if (handle.exit) return;
      throw error;
    }
    this.stopped = stopped;
    if (stopped.left) {
      this.#tell.said(tn('Stopping ({n} process remaining)', 'Stopping ({n} processes remaining)', stopped.left));
      this.#tell.changed();
      throw remain();
    }
    // The answer may come before the last of the output, or after the exit.
    const {why} = await handle.finished;
    this.#end({how: 'stop', stopped, why});
  }

  #exited({code, why}: NativePromptExit) {
    this.#end({how: 'exit', code, why: [why, this.stopped?.left ? t('The Prompt has processes remaining') : ''].filter(Boolean).join('\n')});
  }
  #end(end: End) {
    if (this.#ended) return;
    this.#ended = true;
    this.#measuring?.stop();
    this.#handle?.forget();
    this.#handle = null;
    this.holds = HOLDS_NOTHING;
    this.#tell.ended(end);
  }
}
const remain = () => new Error(t('The Prompt has processes remaining'));
