import {errorText} from '../../../api/errors.ts';
import {every} from '../../../api/runs.ts';
import {connection} from '../../../shipto/connection.ts';
import * as inbox from '../../../shipto/inbox.ts';
import {look, onNews} from '../../../shipto/news.ts';
import {whenShort} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {arrowKeys, h} from '../../ui/dom.ts';
import {whole} from '../../ui/whole.ts';
import type {Context} from '../kit/context.ts';
import {indexLine, type IndexLine} from '../kit/index-line.ts';
import {nameIn, writeName} from '../kit/name-in.ts';
import {deskSearch, placeTabs} from '../kit/places.ts';
import {signInBox, signInLead, signInPlace} from '../kit/sign-in.ts';
import {strokes} from '../kit/strokes.ts';
import {writesInto} from '../kit/typing.ts';
import {copying} from '../kit/common.ts';
import {toUndo, undone} from '../kit/undone.ts';
import {unreachedError, unreachedPlace} from '../kit/unreached.ts';
import {conversation, type ConversationView} from './conversation.ts';
import {InboxPapers} from './papers.ts';

/** What was held open and half written stays as one comes back, and is never carried over to another account. */
let kept: {whose: string; papers: InboxPapers} | null = null;

/** Inbox: the people one talks with down the folder, and the conversation in hand beside them. */
export function inboxPage(ctx: Context): Node[] {
  const index = h('nav', {class: 'place-index', 'aria-label': t('Conversations')}), room = h('section', {class: 'place-room room'});
  const holder = h('div', {class: 'inbox-work'}, h('h1', {class: 'sr-only'}, t('Inbox')), h('div', {class: 'place-frame'}, index, room));
  placeTabs(holder, 'inbox', (id) => void ctx.go(id), {find: deskSearch(ctx)});
  let shown: {stop(): void} | null = null, asked = 0;
  const paint = async () => {
    const mine = ++asked, from = connection();
    shown?.stop();
    shown = null;
    index.replaceChildren();
    if (!from) {
      kept = null;
      room.replaceChildren(signInPlace(t('Sign in'), ...signInLead(t('Signed in, you have a name others can write to.')), signInBox(() => void paint())));
      return;
    }
    let me: inbox.Me;
    try { me = await inbox.me(); } catch (e) {
      if (mine !== asked || !holder.isConnected) return;
      room.replaceChildren(unreachedError(e) ? unreachedPlace(t('Your conversations come back once the Remote answers.'), () => void paint()) : h('p', {class: 'slip failed', role: 'alert'}, errorText(e)));
      return;
    }
    if (mine !== asked || !holder.isConnected) return;
    if (!me.addresses.length) {
      const go = h('button', {type: 'button', class: 'key'}, t('Choose a name'));
      go.addEventListener('click', () => void ctx.go('remote', ['sign-in']));
      room.replaceChildren(signInPlace(t('You have no name yet'), h('p', {}, t('Others write to you by your name.')), h('div', {class: 'keys'}, go)));
      return;
    }
    const whose = JSON.stringify([from.url, me.account]);
    if (kept?.whose !== whose) kept = {whose, papers: new InboxPapers(whose)};
    const desk = new Desk(ctx, holder, index, room, me, kept.papers);
    shown = desk;
    await desk.ready;
  };
  void whole(paint());
  return [holder];
}

class Desk {
  readonly ready: Promise<void>;
  private readonly ctx: Context;
  private readonly holder: HTMLElement;
  private readonly index: HTMLElement;
  private readonly room: HTMLElement;
  private readonly me: inbox.Me;
  private readonly papers: InboxPapers;
  private threads = new Map<string, inbox.Thread>();
  private readonly lines = new Map<string, IndexLine>();
  private readonly people = h('div', {class: 'people'});
  private readonly make = h('button', {type: 'button', class: 'index-row index-next'}, h('span', {class: 'index-word'}, t('New message…'))) as HTMLButtonElement;
  private readonly asking = h('div', {class: 'requests'});
  private readonly failed = h('p', {class: 'index-said failed', role: 'alert'});
  private readonly strokes = strokes(t('Open conversations'), {take: (address) => void this.take(address), line: (address) => this.lines.get(address)?.element});
  /** How far each was read here: an answer on its way from the Remote may not know it yet. */
  private readonly readTo = new Map<string, number>();
  private view: ConversationView | null = null;
  private making = false;
  private turn = 0;
  private listed = 0;
  private drawn = '';
  private ended = false;
  private readonly endings: (() => void)[] = [];

  constructor(ctx: Context, holder: HTMLElement, index: HTMLElement, room: HTMLElement, me: inbox.Me, papers: InboxPapers) {
    this.ctx = ctx; this.holder = holder; this.index = index; this.room = room; this.me = me; this.papers = papers;
    index.append(h('p', {class: 'index-name'}, h('span', {class: 'index-word'}, t('Messages'))), this.failed, this.people, this.make, this.asking);
    index.after(this.strokes.element);
    arrowKeys(index, '.index-row');
    this.make.addEventListener('click', () => this.recipient());
    writesInto(holder, () => this.view?.field ?? room.querySelector<HTMLElement>('.name-in'));
    const timer = every(60_000, () => this.refresh(), {alive: () => this.alive(), ended: () => this.stop(), paced: true});
    this.endings.push(onNews(() => { if (this.alive()) void this.refresh(); }), () => timer.stop());
    this.ready = (async () => {
      await this.refresh();
      // Someone chosen, or begun to be written to, while the list was being read: that stands.
      if (!this.alive() || this.turn) return;
      const first = [...this.threads.values()].find((x) => x.state === 'contact')?.address ?? [...this.threads.keys()][0];
      const at = ctx.wanted()?.[0] ?? papers.active ?? first;
      if (at) await this.take(at); else this.none();
    })();
  }

  private alive() { return !this.ended && this.holder.isConnected; }
  stop() {
    if (this.ended) return;
    this.ended = true;
    this.leave();
    this.strokes.element.remove();
    for (const end of this.endings) end();
  }
  private leave() { this.turn++; this.view?.stop(); this.view = null; }

  private name(address: string) { return this.threads.get(address)?.name || inbox.shown(address); }
  private unread(th: inbox.Thread) { return th.unread > 0 && th.last.time > (this.readTo.get(th.address) ?? -1); }

  private async refresh() {
    if (!this.alive()) return;
    const asked = ++this.listed;
    try {
      const latest = await inbox.threads();
      if (!this.alive() || asked !== this.listed) return;
      this.threads = new Map(latest.map((th) => [th.address, th]));
      this.failed.textContent = '';
    } catch (e) {
      if (!this.alive() || asked !== this.listed) return;
      this.failed.textContent = errorText(e);
    }
    this.paint();
    const th = this.papers.active ? this.threads.get(this.papers.active) : undefined;
    if (th && this.view) await this.view.refresh(th);
  }

  /** The index as things stand; the same people in the same order, only their marks change. */
  private paint() {
    const all = [...this.threads.values()], now = JSON.stringify(all.map((th) => [th.address, this.name(th.address), th.state]));
    if (now !== this.drawn && !this.index.querySelector('.undone')) {
      const held = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('[data-address]')?.dataset.address;
      this.drawn = now;
      this.lines.clear();
      const line = (th: inbox.Thread) => {
        const it: IndexLine = indexLine(th.state === 'request' ? t('{name} asks to write', {name: this.name(th.address)}) : this.name(th.address), {go: () => void this.take(th.address, true), more: () => [
          {word: t('Copy the name'), deed: 'copy', go: () => navigator.clipboard?.writeText(inbox.shown(th.address))},
          {word: t('Block'), deed: 'block', apart: true, go: () => void this.block(th.address)},
        ]});
        it.element.dataset.address = th.address;
        it.element.append(h('time', {class: 'index-sign'}));
        this.lines.set(th.address, it);
        return it.element;
      };
      const asks = all.filter((th) => th.state === 'request');
      this.people.replaceChildren(...all.filter((th) => th.state === 'contact').map(line));
      this.asking.replaceChildren(...asks.map(line));
      if (held) this.lines.get(held)?.key.focus({preventScroll: true});
    }
    this.make.setAttribute('aria-current', String(this.making));
    for (const [address, {element, key}] of this.lines) {
      const th = this.threads.get(address), waits = !!th && this.unread(th), when = element.querySelector('time')!;
      when.textContent = th?.last && !waits && new Date(th.last.time).toDateString() !== new Date().toDateString() ? whenShort(th.last.time) : '';
      if (th?.last) when.dateTime = new Date(th.last.time).toISOString();
      key.setAttribute('aria-current', String(!this.making && address === this.papers.active));
      key.classList.toggle('unread', waits);
      if (waits) key.setAttribute('aria-description', t('Unread')); else key.removeAttribute('aria-description');
    }
    this.strokes.paint([...this.papers.opened].map((address) => ({id: address, name: this.name(address)})), this.making ? null : this.papers.active);
  }

  /** Blocked at once, with the way back where the name stood. */
  private async block(address: string) {
    const line = this.lines.get(address);
    if (!line) return;
    const was = this.threads.get(address)!.state, holder = h('div', {class: 'index-line gone'});
    const going = inbox.setContact(address, 'blocked');
    holder.append(undone(async () => {
      await going;
      await inbox.setContact(address, was === 'contact' ? 'accepted' : 'none');
      holder.replaceWith(line.element);
      await this.refresh();
    }, () => { holder.remove(); this.drawn = ''; if (this.alive()) this.paint(); }, t('Blocked')));
    line.element.replaceWith(holder);
    toUndo(holder);
    try {
      await going;
      const held = this.papers.active === address;
      this.papers.drop(address);
      if (held && this.alive()) await this.take(this.papers.active ?? address);
    } catch (e) { holder.replaceWith(line.element); this.failed.textContent = errorText(e); }
  }

  /** The conversation with `address` in the hand; `keyboard`, on the slip one writes on. */
  private async take(address: string, keyboard = false, ready?: Awaited<ReturnType<typeof inbox.thread>>): Promise<void> {
    if (!this.alive()) return;
    this.leave();
    const mine = this.turn, current = () => this.alive() && mine === this.turn;
    this.making = false;
    this.papers.take(address);
    this.ctx.holds([address], ([to]) => { if (to) void this.take(to); });
    this.paint();
    let thread: Awaited<ReturnType<typeof inbox.thread>>;
    try { thread = ready ?? await inbox.thread(address); } catch (e) {
      if (!current()) return;
      const again = h('button', {type: 'button', class: 'leads'}, t('Try again'));
      again.addEventListener('click', () => void this.take(address, true));
      this.room.replaceChildren(h('h2', {class: 'head large letters-head'}, this.name(address)), h('p', {class: 'slip letters-failed failed', role: 'alert'}, errorText(e), ' ', again));
      return;
    }
    if (!current()) return;
    this.view = conversation({ctx: this.ctx, address, name: this.name(address), mine: inbox.username(this.me), thread, papers: this.papers, active: current,
      changed: () => void this.refresh(),
      read: (time) => {
        this.readTo.set(address, Math.max(time, this.readTo.get(address) ?? -1));
        this.paint();
        void inbox.markRead(address).then(() => look(), () => {});
      },
      answer: async (state) => {
        await inbox.setContact(address, state);
        if (state === 'blocked') this.papers.drop(address);
        await this.refresh();
        if (current()) await this.take(state === 'blocked' ? this.papers.active ?? address : address, true);
      },
      again: () => { if (current()) void this.take(address); },
    });
    this.room.replaceChildren(...this.view.nodes);
    if (keyboard && matchMedia('(pointer: fine)').matches) this.view.field?.focus({preventScroll: true});
  }

  /** No one yet: the name others write to one by. */
  private none() {
    this.leave();
    this.making = false;
    this.paint();
    const name = inbox.username(this.me), copy = h('button', {type: 'button', class: 'key'}, t('Copy'));
    copying(copy, name);
    this.room.replaceChildren(h('section', {class: 'slip letters-none'}, h('h3', {}, name), h('p', {}, t('People write to you by this name.')), h('div', {class: 'keys'}, copy)));
  }

  /** Someone to write to: the name is written where it will stand, and the people one knows who have it are offered under it. */
  private recipient() {
    const back = this.papers.active;
    this.leave();
    this.making = true;
    this.paint();
    const why = h('p', {class: 'failed', role: 'alert'}), found = h('div', {class: 'lines'});
    const known = [...this.threads.values()].filter((th) => th.state !== 'blocked');
    const open = async (typed: string) => {
      const mine = this.turn;
      const to = await inbox.lookup(typed);
      if (!to.reachable || !to.address) throw new Error(to.why ? t(to.why) : t('No one here is called “{name}”.', {name: typed}));
      if (this.me.addresses.some((a) => a.address === to.address)) throw new Error(t('That is you.'));
      const ready = await inbox.thread(to.address);
      if (mine === this.turn && this.alive()) await this.take(to.address, true, ready);
    };
    const draw = (q: string) => {
      const all = known.filter((th) => [this.name(th.address), inbox.shown(th.address)].some((x) => x.toLowerCase().includes(q.toLowerCase()))).slice(0, 8);
      found.replaceChildren(...all.map((th) => {
        const name = this.name(th.address), shown = inbox.shown(th.address);
        const pick = h('button', {type: 'button', class: 'line-pick'}, h('b', {}, name), name === shown ? null : h('span', {class: 'muted'}, ` ${shown}`));
        // Taken before the name is left, which would put it away.
        pick.addEventListener('pointerdown', (e) => e.preventDefault());
        pick.addEventListener('click', () => void this.take(th.address, true));
        return pick;
      }));
    };
    const slip = h('div', {class: 'slip letters-found'}, why, found, h('p', {class: 'muted'}, t('A name, an address or a six-digit code.')));
    const field = nameIn('', {label: t('To'), ghost: t('To'), keep: open, written: draw, back: () => { if (back) void this.take(back); else this.none(); this.make.focus({preventScroll: true}); },
      refused: (reason) => { why.textContent = reason ?? ''; }});
    this.room.replaceChildren(h('h2', {class: 'head large letters-head'}, field), slip);
    draw('');
    arrowKeys(found, '.line-pick');
    field.addEventListener('keydown', (e) => { if (e.key === 'ArrowDown') { e.preventDefault(); found.querySelector<HTMLElement>('.line-pick')?.focus(); } });
    writeName(field);
  }
}
