import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import type {Run} from './sessions.ts';

// While a line runs in a Prompt, what it is doing, said under its output once it has taken a moment (session.ts):
// reading input (Interrupt reaches it: the kernel is paused), running and still talking (Interrupt lands when it next
// stops), sleeping (running, quiet, and Interrupt reaches it: the kernel is paused until its time), or running without
// a word for a while, when a busy worker cannot hear anything and only starting again is sure (what it changed since
// the last line is not written back).

/** What a Prompt can be asked from its activity line, and whether it is running. */
interface ActivityWays {
  live(): boolean;
  interrupt(): void;
  restart(): void;
}

/** The line under a Prompt's output that says what the line running is doing. */
export class Activity {
  // Not a live region: its count goes up each second, which a screen reader would read out each second.
  readonly element = h('div', {class: 'term-activity'});
  /** When the worker last said anything. */
  heard = 0;
  /** Paused with a run open: what runs reads what is typed. */
  inputWait = false;
  /** Asleep with a run open, until this time (Date.now()): it goes on by itself, and hears Interrupt meanwhile. */
  sleepsUntil = 0;
  #ticker = 0;
  readonly #ways: ActivityWays;

  constructor(ways: ActivityWays) { this.#ways = ways; }

  /** `run`, the last line sent, followed each second while it runs; none, or done, what was said goes. */
  follow(run: Run | undefined) {
    clearInterval(this.#ticker);
    if (!this.#ways.live() || !run || run.ms !== null) { this.element.replaceChildren(); return; }
    // Made once for the run and only moved in or out: a button drawn anew each second would drop the keyboard on it.
    const said = h('span', {class: 'muted'});
    const cut = h('button', {class: 'key', type: 'button'}, t('Interrupt'));
    cut.addEventListener('click', () => this.#ways.interrupt());
    const again = h('button', {class: 'key', type: 'button'}, t('Stop and restart'));
    again.addEventListener('click', () => this.#ways.restart());
    const paint = () => {
      if (run.ms !== null || !this.#ways.live()) { clearInterval(this.#ticker); this.element.replaceChildren(); return; }
      const parts = this.#parts(run, said, cut, again);
      const shown = [...this.element.childNodes];
      if (parts.length !== shown.length || parts.some((x, i) => x !== shown[i])) this.element.replaceChildren(...parts);
    };
    paint();
    this.#ticker = window.setInterval(paint, 1000);
  }

  /** What is said of `run` now (`said`, its words), with the buttons that reach it then. */
  #parts(run: Run, said: HTMLElement, cut: HTMLElement, again: HTMLElement): HTMLElement[] {
    const s = Math.floor((Date.now() - run.started) / 1000);
    // A sleep is quiet but heard: quiet is counted from when it is over.
    const now = Date.now(), quiet = Math.floor((now - Math.max(this.heard, Math.min(this.sleepsUntil, now))) / 1000);
    said.textContent = this.inputWait ? t('Waiting for input') : `${t('Running ({n}s)', {n: s})}${quiet >= 5 ? `, ${t('no output')}` : ''}`;
    return this.inputWait ? [said, cut] : s < 2 ? [] : quiet >= 10 ? [said, cut, again] : [said, cut];
  }

  /** The run cut, or the Prompt ended: nothing is said of it any more, at once. */
  end() {
    clearInterval(this.#ticker);
    this.element.replaceChildren();
  }
}
