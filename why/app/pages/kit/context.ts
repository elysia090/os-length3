import type {PurposeId} from '../../host/places.ts';
import type {SearchDesk} from './places.ts';

/**
 * Where the caret goes in a file opened to write in: its start (true), its end, back at `at` (an offset kept when it
 * was left), its saved selection (resume), its name (a file just made), or not in it (false). A Search match keeps
 * the editor's own selection and marks those words at the given line.
 */
export type Writing = boolean | 'end' | 'name' | 'resume' | {at: number} | {match: string};

/** What a page may ask of the shell. */
export interface Context extends SearchDesk {
  /** Go to `id`, at the thing in it named by `at` if given: settles once its page is drawn. */
  go(id: PurposeId, at?: readonly string[]): Promise<void>;
  /** The thing this place was come to for, if it was for one: told once, to the page as it is drawn. */
  wanted(): string[] | null;
  /**
   * The thing the page shows now, by the words that name it: it has its own address, and is a step for Back. `show`
   * brings out another of the same page's when Back or Forward comes to it.
   */
  holds(at: readonly string[], show: (at: string[]) => void, instead?: boolean): void;
  /** Open a repo in Forge, at `path` inside it if given (at `line` of it); with `write`, the caret goes into that file
   * (forge/file-paper.ts). */
  openRepo(name: string, path?: string, write?: Writing, line?: number): void;
  /** A repo's Prompt, in Forge. */
  openPrompt(name: string): void;
  /** Where in `path` of `repo` Forge is read or written (an offset), kept as where the person left off. */
  leftAt(repo: string, path: string, at: number): void;
  /** Record the repo Forge shows, without leaving or redrawing the page. */
  remember(name: string): void;
  /** The file last read in Forge, kept from one visit to the next: where the person left off. */
  readonly leftOff: {repo: string; path: string; at: number | null; time?: number} | null;
  rerender(): void;
}
