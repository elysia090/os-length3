import {h, arrowKeys} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {t} from '../../../text/i18n.ts';
import {boardNew, serverNew} from '../../../shipto/news.ts';
import * as servers from '../../../shipto/servers.ts';
import {indexLine, type IndexLine} from '../kit/index-line.ts';
import {openMenu, type Menu, type MenuLine} from '../kit/menu.ts';
import {nameIn, Taken, writeName} from '../kit/name-in.ts';
import {toUndo, undone} from '../kit/undone.ts';
import {current, type Here, type Shown} from './parts.ts';

export interface RoomWays {
  /** Server `id` brought out, or a thread of another's server, alone. */
  show(id: string): void;
  alone(b: Shown): void;
  thread(id: string): void;
  /** The people of this server, the repos shown to them and who else may write. */
  members(): void;
  newServer(): void;
  newThread(): void;
  /** The server in hand given another name. */
  rename(name: string): Promise<void>;
  /** Its threads changed here: drawn again. */
  changed(): void;
}

/** What Server is chosen among: the server's name, which is the way to the others, and its threads. */
export class Rooms {
  readonly element = h('nav', {class: 'place-index', 'aria-label': t('Threads')});
  readonly name = h('button', {type: 'button', class: 'index-name', 'aria-haspopup': 'menu', 'aria-expanded': 'false'}) as HTMLButtonElement;
  private readonly list = h('div', {class: 'threads'});
  private readonly make = h('button', {type: 'button', class: 'index-row index-next'}, h('span', {class: 'index-word'}, t('New thread…'))) as HTMLButtonElement;
  private readonly rows = new Map<string, IndexLine>();
  private readonly here: Here;
  private readonly ways: RoomWays;
  private drawn = '';

  constructor(here: Here, ways: RoomWays) {
    this.here = here;
    this.ways = ways;
    this.element.append(this.name, this.list, this.make);
    arrowKeys(this.element, '.index-name, .index-row');
    this.name.addEventListener('click', () => openMenu(this.name, t('Servers'), this.choices()));
    this.make.addEventListener('click', () => ways.newThread());
  }

  /** The servers and the threads one is a guest in, then what is done with the one in hand; last, one more. */
  private choices(): MenuLine[] {
    const room = current(this.here), ours = new Set(this.here.list.flatMap((s) => s.boards.map((b) => b.id)));
    return [
      ...this.here.list.map((s) => ({word: s.name, checked: s === room, unread: s !== room && serverNew(s.id), go: () => { if (s !== room) this.ways.show(s.id); }})),
      ...servers.guestBoards().filter(({id}) => !ours.has(id)).map(({id, here}) => ({word: t('{thread} (guest)', {thread: here.name}), checked: !room && this.here.board === id,
        go: () => this.ways.alone({id, name: here.name, member: false, guests: true, server: here.server})})),
      ...(room ? [{word: t('Members'), deed: 'members', apart: true, go: () => this.ways.members()}] : []),
      ...(room?.owner ? [{word: t('Rename'), deed: 'rename', go: () => this.rename()}] : []),
      ...(this.here.signedIn ? [{word: t('New server…'), deed: 'new', apart: true, go: () => this.ways.newServer()}] : []),
    ];
  }

  private rename() {
    const why = h('p', {class: 'name-taken', role: 'alert'});
    const back = (stay: boolean) => { field.replaceWith(this.name); why.remove(); if (stay) this.name.focus({preventScroll: true}); };
    const field = nameIn(current(this.here)!.name, {label: t('New name'), keep: async (name) => { await this.ways.rename(name); back(true); }, back,
      refused: (reason) => { why.textContent = reason ?? ''; if (reason) field.after(why); else why.remove(); }});
    field.classList.add('index-name');
    this.name.replaceWith(field);
    writeName(field);
  }

  /** The keyboard on the thread in hand, come back from a step away. */
  focus() { (this.rows.get(this.here.board ?? '')?.key ?? this.make).focus({preventScroll: true}); }

  private threadLines(b: Shown, line: IndexLine): MenuLine[] {
    const room = current(this.here), ref = room?.boards.find((x) => x.id === b.id);
    if (!room || !ref) return [];
    const set = (change: {open?: boolean; guests?: boolean}) => servers.setBoard(b.id, change).then((n) => { ref.open = n.open; ref.guests = n.guests; this.ways.changed(); });
    const copy: MenuLine = {word: t('Save a copy'), deed: 'copy', stay: true, go: async (m) => {
      try { save(`${room.name}-${b.name}.md`, await servers.archive(b.id, true)); m.close(true); } catch (e) { m.say(e instanceof Error ? e.message : String(e)); }
    }};
    if (!room.owner) return [copy];
    const names = room.boards.filter((x) => !x.gone && x.id !== b.id);
    return [
      {word: t('Rename'), deed: 'rename', go: () => line.rename(t('New name'), async (name) => {
        const other = names.find((x) => x.name.toLowerCase() === name.toLowerCase());
        if (other) throw new Taken(other.name);
        ref.name = (await servers.setBoard(b.id, {name})).name;
      }, () => { this.ways.changed(); this.rows.get(b.id)?.key.focus({preventScroll: true}); })},
      ref.open ? {word: t('Members only'), deed: 'close', stay: true, go: (m) => void this.narrow(m, b, () => set({open: false}))}
        : {word: t('Open to everyone'), deed: 'open', stay: true, go: (m) => m.ask({says: [t('Anyone can read {thread}, signed in or not.', {thread: b.name})], verb: t('Open'), gone: false, act: () => set({open: true})})},
      ref.guests ? {word: t('Guests…'), deed: 'guests', go: () => this.ways.members()}
        : {word: t('Take guests'), deed: 'guests', stay: true, go: (m) => m.ask({says: [...(ref.open ? [] : [t('Anyone can read {thread}, signed in or not.', {thread: b.name})]),
          t('People you hand a link to can write in it.')], verb: t('Take guests'), gone: false, act: async () => { await set({guests: true}); this.ways.members(); }})},
      copy,
      {word: t('Delete'), deed: 'delete', apart: true, go: () => this.drop(b, ref, line)},
    ];
  }

  /** No longer open: who can no longer write in it is said first, if anyone is in. */
  private async narrow(menu: Menu, b: Shown, act: () => Promise<void>) {
    const in_ = await servers.guestsOf(b.id).catch(() => ({guests: [], invites: []}));
    if (!in_.guests.length && !in_.invites.length) { menu.close(true); void act(); return; }
    menu.ask({says: [t('Its guests can no longer write in it, and links handed out stop working.')], verb: t('Members only'), act});
  }

  /** Gone at once, with the way back where it stood (the Remote holds it thirty days). */
  private drop(b: Shown, ref: servers.BoardRef, line: IndexLine) {
    const holder = h('div', {class: 'index-line gone'});
    const going = servers.removeBoard(b.id).then((r) => { ref.gone = r.until; });
    const element = undone(async () => {
      await going;
      await servers.bringBackBoard(b.id);
      delete ref.gone;
      holder.replaceWith(line.element);
      this.ways.changed();
    }, () => { holder.remove(); });
    holder.append(element);
    line.element.replaceWith(holder);
    toUndo(holder);
    going.then(() => { if (this.here.board === b.id) this.ways.changed(); }, (e: unknown) => {
      if (holder.isConnected) holder.replaceWith(line.element, h('p', {class: 'failed', role: 'alert'}, e instanceof Error ? e.message : String(e)));
    });
  }

  /** `making`: the name of what is made next is being written, so its line has the stamp. `away`: no thread is on the sheet. */
  paint(making: 'thread' | 'server' | null = null, away = false) {
    const room = current(this.here), name = room?.name ?? this.here.shown[0]?.server ?? '';
    this.name.replaceChildren(h('span', {class: 'index-word'}, this.here.signedIn || room ? name || t('Servers') : t('Open threads')), ...(this.here.signedIn ? [mark('down')] : []));
    this.name.disabled = !this.here.signedIn;
    const other = this.here.list.some((s) => s !== room && serverNew(s.id));
    this.name.classList.toggle('unread', other);
    if (other) this.name.setAttribute('aria-description', t('New posts in another server')); else this.name.removeAttribute('aria-description');
    this.name.setAttribute('aria-current', String(away && !making));
    this.make.hidden = !room;
    this.make.setAttribute('aria-current', String(making === 'thread'));
    const now = JSON.stringify(this.here.shown.map((b) => [b.id, b.name]));
    if (now !== this.drawn && !this.list.querySelector('.name-in, .undone')) {
      const held = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('.threads [data-board]')?.dataset.board;
      this.drawn = now;
      this.rows.clear();
      for (const b of this.here.shown) {
        const line: IndexLine = indexLine(b.name, {go: () => this.ways.thread(b.id), ...(room ? {more: () => this.threadLines(b, line)} : {})});
        line.element.dataset.board = b.id;
        this.rows.set(b.id, line);
      }
      this.list.replaceChildren(...[...this.rows.values()].map((line) => line.element));
      if (held) this.rows.get(held)?.key.focus({preventScroll: true});
    }
    for (const [id, {key}] of this.rows) {
      key.setAttribute('aria-current', String(!making && !away && id === this.here.board));
      const unread = id !== this.here.board && boardNew(id);
      key.classList.toggle('unread', unread);
      if (unread) key.setAttribute('aria-description', t('New posts')); else key.removeAttribute('aria-description');
    }
  }
}

/** `text` saved on this device as file `name`. */
function save(name: string, text: string) {
  const a = h('a', {href: URL.createObjectURL(new Blob([text], {type: 'text/markdown'})), download: name.replace(/[^\p{L}\p{N}_.-]+/gu, '-')}) as HTMLAnchorElement;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 10_000);
}
