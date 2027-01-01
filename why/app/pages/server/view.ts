import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {connection} from '../../../shipto/connection.ts';
import {me, type Me} from '../../../shipto/inbox.ts';
import {boardNew, onNews} from '../../../shipto/news.ts';
import * as servers from '../../../shipto/servers.ts';
import {deskSearch, placeTabs} from '../kit/places.ts';
import {goToPlan} from '../kit/plan-gate.ts';
import {signInBox, signInLead, signInPlace} from '../kit/sign-in.ts';
import {writesInto} from '../kit/typing.ts';
import {undone} from '../kit/undone.ts';
import {unreachedError, unreachedPlace} from '../kit/unreached.ts';
import type {Context} from '../kit/context.ts';
import {newServer, newThread} from './making.ts';
import {members} from './members.ts';
import {current, remember, remembered, type At, type Here, type Shown} from './parts.ts';
import {seeRepo} from './repo.ts';
import {Rooms} from './rooms.ts';
import {cameTo, seenNow} from './talk.ts';
import {thread} from './thread.ts';

/** What the room holds: the thread in hand, or a step away from it. */
type Holds = 'thread' | 'members' | 'repo' | 'new thread' | 'new server';

interface ViewWays {
  ctx: Context;
  /** Built again, for who is here now (the Remote answered, or one signed in). */
  again(): void;
}

/** Server: a server's threads down the folder, and the one in hand beside them. */
export class ServerView {
  readonly work: HTMLElement;
  private readonly ways: ViewWays;
  private readonly here: Here;
  /** Where one was when Server was last on screen: its server and thread (or led here to make one). */
  private readonly at: At;
  /** Come to, to make a server. */
  private wantsNew: boolean;
  /** The thread last held in each server while this desk is open. */
  private readonly last = new Map<string, string>();
  private readonly rooms: Rooms;
  private readonly room = h('section', {class: 'place-room room'});
  private holds: Holds = 'thread';
  /** What the thread on the page does as it is left, and as news comes. */
  private reading: {news(): void; stop(): void; field: HTMLElement | null} | null = null;
  /** Who one is, to know oneself among the people; not known (away), no one is, and nothing else changes. */
  private readonly myself: Promise<Me | null>;

  constructor(ways: ViewWays) {
    this.ways = ways;
    const asked = ways.ctx.wanted();
    this.at = asked && asked[0] !== 'new' ? {server: asked[0], board: asked[1]} : remembered();
    this.wantsNew = asked?.[0] === 'new';
    this.here = {signedIn: connection() !== null, list: [], shown: [], serverId: null, board: null};
    this.rooms = new Rooms(this.here, {
      show: (id) => this.show(id),
      alone: (b) => this.alone(b),
      thread: (id) => this.open(id),
      members: () => this.members(),
      newServer: () => this.makeServer(),
      newThread: () => this.makeThread(),
      changed: () => this.changed(),
      rename: async (name) => {
        const s = current(this.here)!;
        s.name = (await servers.renameServer(s.id, name)).name;
        for (const b of this.here.shown) b.server = s.name;
        this.rooms.paint(null, this.holds === 'members' || this.holds === 'repo');
      },
    });
    this.work = h('div', {class: 'server-work'}, h('h1', {class: 'sr-only'}, 'Server'), h('div', {class: 'place-frame'}, this.rooms.element, this.room));
    placeTabs(this.work, 'server', (id) => void ways.ctx.go(id), {find: deskSearch(ways.ctx), onCurrent: () => this.back()});
    writesInto(this.work, () => this.holds === 'thread' ? this.reading?.field ?? null : null);
    this.myself = this.here.signedIn ? me().catch(() => null) : Promise.resolve(null);
    const unhear = onNews(() => {
      // Put away (or built again), this one hears no more.
      if (!this.work.isConnected) { unhear(); return; }
      this.rooms.paint(this.making(), this.holds === 'members' || this.holds === 'repo');
      this.reading?.news();
      const on = this.here.shown.find((b) => b.id === this.here.board);
      if (this.holds === 'thread' && on?.member && boardNew(on.id)) cameTo(on.id);
    });
    const held = servers.heldInvite();
    void (this.here.signedIn ? this.readServers(held) : this.readOpen(held));
  }

  private making() { return this.holds === 'new thread' ? 'thread' : this.holds === 'new server' ? 'server' : null; }

  /** Escape, and the tab in hand: from a step away, back to the thread; from the thread itself, nothing to go back from. */
  back(): boolean {
    if (this.holds === 'thread') return false;
    if (this.holds === 'repo') { this.members(); return true; }
    if (this.here.serverId) this.show(this.here.serverId); else if (this.before) this.show(this.before); else return false;
    this.rooms.focus();
    return true;
  }
  /** The server on screen when making another began: Escape goes back to it. */
  private before: string | null = null;

  // ---- first: what there is ----

  /** One's servers, at the one last seen; opened by an invitation's link, its thread. Drawn at once from what is known. */
  private async readServers(held: {board: string} | null) {
    const known = held ? null : servers.lastServers();
    if (known?.length) { this.here.list = known; this.opening(); }
    try {
      const fresh = await servers.servers();
      if (known?.length) { this.tookFresh(fresh); return; }
      this.here.list = fresh;
      if (held) { const b = await this.invited(held); if (b) this.alone(b); return; }
      this.opening();
    } catch (e) { if (!known?.length) this.failed(e, t('Your servers come back once the Remote answers.')); }
  }

  private opening() {
    if (this.wantsNew) { this.wantsNew = false; this.makeServer(); return; }
    // Left at (or led to, from Home) a thread written in as a guest: that one, alone.
    const guest = !this.at.server && this.at.board ? servers.guestBoards().find((g) => g.id === this.at.board) : undefined;
    if (guest && !this.here.list.some((s) => s.boards.some((b) => b.id === guest.id))) {
      this.alone({id: guest.id, name: guest.here.name, member: false, guests: true, server: guest.here.server});
      return;
    }
    const first = this.here.list.find((s) => s.id === this.at.server) ?? this.here.list[0];
    if (this.at.making || !first) {
      this.before = first?.id ?? null;
      remember({server: first?.id});
      this.makeServer();
    } else this.show(first.id, this.at.server === first.id ? this.at.board : undefined);
  }

  /** The list read again under one drawn from what was known: only what changed moves. */
  private tookFresh(fresh: servers.Server[]) {
    const on = this.here.serverId, was = this.here.list.find((s) => s.id === on), now = fresh.find((s) => s.id === on);
    const threads = (s?: servers.Server) => JSON.stringify(s?.boards.map((b) => [b.id, b.name, b.open, b.guests, !!b.gone]) ?? null);
    this.here.list = fresh;
    if (on && !now) { this.next(); return; }
    if (now && threads(was) !== threads(now)) this.changed(); else this.rooms.paint(this.making(), this.holds === 'members' || this.holds === 'repo');
  }

  /** Signed out: the threads open to everyone, and an invitation's among them. */
  private async readOpen(held: {board: string} | null) {
    const anyones = (l: {id: string; name: string; guests: boolean; server: string}[]): Shown[] => l.map((b) => ({id: b.id, name: b.name, member: false, guests: b.guests, server: b.server}));
    const known = held ? null : servers.lastOpenBoards();
    if (known) this.drawOpen(anyones(known), null);
    try {
      const got = await servers.openBoards();
      if (known) { if (JSON.stringify(got) !== JSON.stringify(known)) this.ways.again(); return; }
      let shown = anyones(got);
      if (held && !shown.some((b) => b.id === held.board && b.guests)) {
        const b = await this.invited(held);
        if (!b) return;
        shown = [b, ...shown.filter((x) => x.id !== b.id)];
      }
      this.drawOpen(shown, held);
    } catch (e) { if (!known) this.failed(e, t('Open threads come back once the Remote answers.')); }
  }

  private drawOpen(shown: Shown[], held: {board: string} | null) {
    this.here.shown = shown;
    if (!shown.length) {
      this.stand(signInPlace(t('Sign in'), ...signInLead(t('A server is a place for a few people: threads, things to do and the repos you show them.')), signInBox(() => this.ways.again())));
      return;
    }
    this.open((shown.find((b) => b.id === (held?.board ?? this.at.board)) ?? shown[0]!).id);
  }

  /** Not read: said where the thread would be; out of reach, drawn again by itself once the Remote answers. */
  private failed(e: unknown, what: string) {
    this.stand(unreachedError(e) ? unreachedPlace(what, () => this.ways.again()) : h('p', {class: 'slip failed'}, errorText(e)));
  }

  /** Opened by an invitation's link: one of its people already needs none, and is shown it in its server. */
  private async invited(held: {board: string}): Promise<Shown | null> {
    const s = this.here.list.find((x) => x.boards.some((b) => b.id === held.board && !b.gone));
    if (s) { servers.dropInvite(); this.show(s.id, held.board); return null; }
    const b = await servers.openBoard(held.board).catch(() => null);
    if (b?.guests) return {id: b.id, name: b.name, member: false, guests: true, server: b.server.name};
    servers.dropInvite();
    this.here.shown = [];
    this.stand(h('p', {class: 'slip failed'}, t('This invitation no longer opens anything. Ask for a new one.')));
    return null;
  }

  // ---- what is shown ----

  /** Something alone in the room, no thread chosen. */
  private stand(...nodes: Node[]) {
    this.leave();
    this.here.board = null;
    this.room.replaceChildren(...nodes);
    this.rooms.paint(this.making(), this.holds === 'members' || this.holds === 'repo');
  }
  private leave() { this.reading?.stop(); this.reading = null; }

  /** Server `id`, at thread `board` (or the one last seen, or its first). */
  private show(id: string, board?: string) {
    const s = this.here.list.find((x) => x.id === id);
    if (!s) { this.makeServer(); return; }
    this.here.serverId = id;
    this.here.shown = this.threadsOf(s);
    const want = board ?? this.last.get(id);
    const at = this.here.shown.find((b) => b.id === want) ?? this.here.shown[0];
    if (at) this.open(at.id); else this.makeThread();
  }
  private threadsOf = (s: servers.Server): Shown[] => s.boards.filter((b) => !b.gone).map((b) => ({id: b.id, name: b.name, member: true, guests: b.guests, server: s.name}));

  /** A thread outside the servers one is in. */
  private alone(b: Shown) {
    this.here.serverId = null;
    this.here.shown = [b];
    this.open(b.id);
  }

  private open(id: string) {
    const b = this.here.shown.find((x) => x.id === id);
    if (!b) return;
    const had = this.reading?.field && document.activeElement === this.reading.field;
    this.leave();
    this.holds = 'thread';
    this.here.board = id;
    if (this.here.serverId) this.last.set(this.here.serverId, id);
    remember({server: this.here.serverId ?? undefined, board: id});
    if (this.here.serverId) this.ways.ctx.holds([this.here.serverId, id], ([server, board]) => { if (server) this.show(server, board); });
    const it = thread(b, this.here, {
      ctx: this.ways.ctx,
      signIn: () => void this.ways.ctx.go('remote'),
      members: () => this.members(),
      thread: (to) => this.open(to),
      again: () => { if (this.here.board === id) this.open(id); },
    });
    this.reading = it;
    this.room.dataset.holds = 'thread';
    this.room.replaceChildren(...it.nodes);
    this.rooms.paint();
    if (had) it.field?.focus({preventScroll: true});
    requestAnimationFrame(() => seenNow());
  }

  /** The server in hand changed (a thread more, fewer, or put right): the index follows, and the room if what it held is gone. */
  private changed() {
    const s = current(this.here);
    if (!s) return;
    const on = this.here.shown.find((b) => b.id === this.here.board);
    this.here.shown = this.threadsOf(s);
    const now = this.here.shown.find((b) => b.id === this.here.board);
    if (this.holds === 'thread' && !now) { if (this.here.shown[0]) this.open(this.here.shown[0].id); else this.makeThread(); }
    else if (this.holds === 'thread' && on && now && on.guests !== now.guests) this.open(now.id);
    else {
      const head = this.holds === 'thread' && now && this.room.querySelector('#thread-name');
      if (head) head.textContent = now.name;
      this.rooms.paint(this.making(), this.holds === 'members' || this.holds === 'repo');
    }
  }

  // ---- a step away from the thread ----

  private step(holds: Holds, ...nodes: Node[]) {
    this.leave();
    this.holds = holds;
    this.room.dataset.holds = holds;
    this.room.replaceChildren(...nodes);
    this.rooms.paint(this.making(), this.holds === 'members' || this.holds === 'repo');
  }

  private makeServer() {
    this.before = this.here.serverId ?? this.before;
    this.here.serverId = null;
    this.here.shown = [];
    this.here.board = null;
    const it = newServer({
      made: (s) => { this.here.list.push(s); this.show(s.id); },
      back: () => void this.back(),
      broughtBack: async (id) => { this.here.list = await servers.servers(); this.show(id); },
      plan: () => goToPlan(this.ways.ctx),
    });
    this.step('new server', ...it.nodes);
    queueMicrotask(it.focus);
  }

  private makeThread() {
    if (!current(this.here)) return;
    const it = newThread(this.here, {made: (id) => this.show(this.here.serverId!, id), back: () => { if (this.here.shown.length) this.back(); }});
    this.here.board = null;
    this.step('new thread', ...it.nodes);
    queueMicrotask(it.focus);
  }

  private members() {
    const s = current(this.here);
    if (!s) return;
    this.step('members', ...members(s, {
      isMe: async (address) => !!(await this.myself)?.addresses.some((a) => a.address === address),
      write: (address) => void this.ways.ctx.go('inbox', [address]),
      seeRepo: (r) => this.step('repo', ...seeRepo(r, {back: () => this.members(), forge: () => this.ways.ctx.openRepo(r.name)})),
      left: () => this.next(),
      deleted: () => this.deleted(s),
    }));
  }

  /** The server is gone from here: the next one, or making one. */
  private next() {
    const id = this.here.serverId;
    this.here.list = this.here.list.filter((s) => s.id !== id);
    this.here.serverId = null;
    this.before = null;
    if (this.here.list[0]) this.show(this.here.list[0].id); else this.makeServer();
  }

  /** Deleted, its name stays with the way back until one goes to another. */
  private deleted(s: servers.Server) {
    this.here.list = this.here.list.filter((x) => x !== s);
    this.here.serverId = null;
    this.here.shown = [];
    this.stand(h('h2', {class: 'head room-head'}, s.name), h('p', {class: 'room-making'}, undone(async () => {
      await servers.bringBack(s.id);
      this.here.list = await servers.servers();
      this.show(s.id);
    }, () => {})));
  }
}
