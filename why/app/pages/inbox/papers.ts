import {Drafts} from '../../../home/drafts.ts';

/** The conversations held open, in the order they were picked up, and where each was left. */
export class InboxPapers {
  readonly opened = new Set<string>();
  readonly drafts: Drafts;
  readonly scroll = new Map<string, number>();
  active: string | null = null;

  constructor(whose: string) { this.drafts = new Drafts(`inbox.${whose}`); }

  take(address: string) { this.opened.add(address); this.active = address; }

  /** Put out of the hand: the one picked up before it, if any, is in it. */
  drop(address: string) {
    this.opened.delete(address);
    this.scroll.delete(address);
    if (this.active === address) this.active = [...this.opened].at(-1) ?? null;
  }
}
