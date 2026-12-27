// A repo's shell as the page that shows it sees it, wherever it runs: on this machine (native.ts) or in the Linux
// machine of a Worker (guest.ts). It is made once for one Prompt, starts once, and says once how it ended.
import type {Stopped} from '../../api/host.ts';
import type {Modes} from './keys.ts';

/** The terminal's size, as programs are told it: a screen as wide as a box on the desk. */
export const SCREEN = {cols: 80, rows: 24};

/** What a shell holds, as the machine or the Worker last said it: bytes, bytes it could let go of, processes, whether it
 * is still being prepared (.packages, .setup), and what the last letting go gave back. */
export interface Holds { memory: number; spare: number; processes: number; preparing: boolean; freed: number | null }
export const HOLDS_NOTHING: Holds = {memory: 0, spare: 0, processes: 0, preparing: false, freed: null};

/** How a shell ended: its program's exit, stopped by the person, it broke, or it never started. */
export type End = {how: 'exit'; code: number; why?: string} | {how: 'stop'; stopped?: Stopped; why?: string} | {how: 'halt' | 'start'; why: string};

export interface ShellEvents {
  /** On its way to starting: where it is, or null once only the shell itself is waited for. */
  starting(said: string | null): void;
  /** It takes input. `note`: what is missing from it. */
  started(note?: string): void;
  output(text: string): void;
  modes(modes: Modes): void;
  /** Nothing runs in it: what the program in front waits for. */
  waits(why: 'input' | 'time' | 'other', milliseconds: number): void;
  /** What it holds changed, or whether it is stopping. */
  changed(): void;
  /** Something of the repo could not be saved; or, while it stops, what keeps it. */
  said(text: string): void;
  /** Once. `late`: what turned out missing after the end, or null. */
  ended(end: End, late?: Promise<string | null>): void;
}

export interface Shell {
  /** The distribution's root on this machine, or the same root in a machine of the page's. */
  readonly on: 'root' | 'why';
  readonly holds: Holds;
  readonly modes: Modes;
  /** Whether it takes input. */
  readonly live: boolean;
  /** Its end was asked for and has not come. Input is closed from then on, also after a stop that left processes. */
  readonly stopping: boolean;
  readonly stopped: Stopped | null;
  /** Whether it says where its prompt line begins and ends (OSC 133). */
  readonly framed: boolean;
  /** A start that fails is an end. */
  start(): Promise<void>;
  /** Rejects with why it was not taken. */
  input(text: string): Promise<void>;
  endOfInput(): void;
  /** False where this shell's host cannot send it. */
  signal(number: number): boolean;
  /** The line run last ended; kept once what it changed is in the repo. */
  lineEnded(): Promise<void>;
  /** Let go of what can be read again. */
  free(): void;
  /** Kept once it has ended; rejects while processes remain, and may be asked again. */
  stop(): Promise<void>;
}
