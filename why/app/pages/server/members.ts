import {h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {day} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {every} from '../../../api/runs.ts';
import {lookup, send, shown as named, shownAs, threads} from '../../../shipto/inbox.ts';
import * as servers from '../../../shipto/servers.ts';
import {copying} from '../kit/common.ts';
import {moreKey, openMenu, type MenuLine} from '../kit/menu.ts';
import {nameIn, writeName} from '../kit/name-in.ts';
import {key} from './parts.ts';

// Who is in a server, and what reaches past it: its people, the repos shown to them, and the guests of its threads.

export interface MemberWays {
  isMe(address: string): Promise<boolean>;
  /** A conversation with them, in the Inbox. */
  write(address: string): void;
  seeRepo(r: servers.ShownRepo): void;
  /** One left it. */
  left(): void;
  /** It was deleted, and can be put back. */
  deleted(): void;
}

/** How often its people are looked at again: someone asked in accepts on a device of their own. */
const EVERY = 15_000;

/** A line of a slip: what it is, what is said of it at the right, and what can be done with it after its words. */
function line(name: Node | string, said: Node | string | null, more: {name: string; lines: () => readonly MenuLine[]} | null, under: string | null = null): HTMLElement {
  const element = h('div', {class: 'line has-more'}, h('span', {class: 'line-name'}, name));
  if (more) element.append(moreKey(element, more.name, more.lines, element));
  if (said) element.append(h('span', {class: 'line-said'}, said));
  if (under) element.append(h('span', {class: 'line-under'}, under));
  return element;
}
const slip = (title: string, ...body: (Node | null)[]) => h('section', {class: 'slip'}, h('h3', {}, title), ...body);

export function members(s: servers.Server, ways: MemberWays): Node[] {
  const people = h('div', {class: 'lines'}), repos = h('div', {class: 'lines'}), failed = h('p', {class: 'failed', role: 'alert'});
  const left = h('div', {class: 'room-column'}, slip(t('Members'), people, failed), ...s.boards.filter((b) => b.guests && !b.gone).map((b) => guests(b)));
  const right = h('div', {class: 'room-column'}, slip(t('Repos shown here'), repos), ending(s, ways, () => all, () => mine));
  let all: servers.Person[] = [], mine: string | null = null;
  const drawPeople = () => people.replaceChildren(...all.map((p) => person(s, p, mine, ways, readPeople)), add(s, () => all, readPeople));
  const readPeople = async () => {
    const now = await servers.people(s.id);
    if (JSON.stringify(now) === JSON.stringify(all) && people.childElementCount) return;
    all = now;
    mine = (await Promise.all(all.map(async (p) => ((await ways.isMe(p.address)) ? p.address : null)))).find(Boolean) ?? null;
    drawPeople();
  };
  const readRepos = async () => {
    const [shown, own] = await Promise.all([servers.shownIn(s.id), servers.seenAll()]);
    const lines = [...own.map((x) => ownRepo(s, x, shown.find((y) => y.mine && y.name === x.name), own, () => mine, ways, readRepos)),
      ...shown.filter((x) => !x.mine).map((x) => othersRepo(s, x, ways, readRepos))];
    repos.replaceChildren(...(lines.length ? lines : [h('p', {class: 'muted'}, t('Nothing of yours is on the Remote yet.'))]));
  };
  const said = (e: unknown) => { failed.textContent = errorText(e); };
  void readPeople().catch(said);
  void readRepos().catch((e: unknown) => repos.replaceChildren(h('p', {class: 'failed', role: 'alert'}, errorText(e))));
  // Read again under the page, but not under a hand.
  every(EVERY, async () => { if (!people.contains(document.activeElement) && !document.querySelector('.menu')) await readPeople(); }, {alive: () => people.isConnected, paced: true});
  return [h('h2', {class: 'head room-head'}, s.name), h('p', {class: 'room-people'}, named(s.address)), h('div', {class: 'room-columns'}, left, right)];
}

// ---- its people: anyone in it adds someone they know; only its owner takes someone out ----

function person(s: servers.Server, p: servers.Person, mine: string | null, ways: MemberWays, again: () => Promise<void>): HTMLElement {
  const name = named(p.address), me = p.address === mine;
  const lines = (): MenuLine[] => [
    ...(p.address ? [{word: t('Write a message'), deed: 'write', go: () => ways.write(p.address)}] : []),
    ...(s.owner ? [{word: t('Remove'), deed: 'remove', stay: true, gone: true, go: (m: import('../kit/menu.ts').Menu) => m.ask({says: [t('{who} no longer reads or writes here.', {who: name})], verb: t('Remove'),
      act: async () => { await servers.removePerson(s.id, p.address || p.id || ''); await again(); }})}] : []),
  ];
  return line(h('b', {}, name), p.owner ? t('Owner') : me ? t('You') : null, me || !p.address && !s.owner ? null : {name, lines});
}

/** The last line adds: a name is written there, one's contacts who are not in it offered under it as it is. */
function add(s: servers.Server, people: () => servers.Person[], again: () => Promise<void>): HTMLElement {
  const word = h('button', {type: 'button', class: 'line-next'}, t('Add someone…')) as HTMLButtonElement;
  const element = h('div', {class: 'line adding'}, word), said = h('p', {class: 'line-under', role: 'status'});
  const ways: servers.AddWays = {lookup: (x) => lookup(x), add: (id, address) => servers.addPerson(id, address), ask: (address, body, server) => send(address, body, 'message', {server})};
  word.addEventListener('click', async () => {
    const offered = h('div', {class: 'lines offered'});
    let known: string[] = [];
    const back = (stay: boolean) => { field.replaceWith(word); offered.remove(); if (stay) word.focus({preventScroll: true}); };
    const put = async (who: string) => {
      const r = await servers.addByName(s, who, people().map((p) => p.address), ways);
      said.className = 'line-under';
      said.textContent = r.is === 'in' ? '' : r.is === 'already' ? t('{who} is in it already.', {who: named(r.address)}) : t('Asked. {who} is in once they accept, in their Inbox.', {who: named(r.address)});
      back(true);
      if (r.is === 'in') await again();
    };
    const draw = (q: string) => offered.replaceChildren(...known.filter((x) => named(x).toLowerCase().includes(q.toLowerCase())).slice(0, 5).map((x) => {
      const b = h('button', {type: 'button', class: 'line-pick'}, named(x));
      // Taken before the name is left, which would put the line back.
      b.addEventListener('pointerdown', (e) => e.preventDefault());
      b.addEventListener('click', () => void put(x).catch((e: unknown) => { said.className = 'line-under failed'; said.textContent = errorText(e); }));
      return b;
    }));
    const field = nameIn('', {label: t('Username or invite code'), keep: put, back, written: draw,
      refused: (why) => { said.className = 'line-under failed'; said.textContent = why ?? ''; }});
    said.textContent = '';
    word.replaceWith(field);
    element.append(said, offered);
    writeName(field);
    known = await threads().then((l) => l.filter((x) => x.state === 'contact' && !people().some((p) => p.address === x.address)).map((x) => x.address), () => []);
    if (field.isConnected) draw(field.querySelector('.name-in')?.textContent ?? '');
  });
  return element;
}

// ---- the repos: each of one's own is shown to no one here, to its members, or to everyone under the server's name ----

function ownRepo(s: servers.Server, x: servers.RepoSeen, shown: servers.ShownRepo | undefined, own: servers.RepoSeen[], mine: () => string | null, ways: MemberWays, again: () => Promise<void>): HTMLElement {
  const everyone = shown?.asServer === s.id, now = everyone ? 'everyone' : shown ? 'members' : 'none';
  const word = {none: t('Not shown'), members: t('Members'), everyone: t('Everyone')};
  const failed = h('span', {class: 'line-under failed', role: 'alert'});
  const to = async (next: keyof typeof word) => {
    failed.textContent = '';
    if (next === 'everyone') await servers.setSeen(x.name, 'everyone', {as: s.id});
    else if (next === 'none') { if (everyone) await servers.setSeen(x.name, 'servers', {servers: servers_(own, x.name)}); await servers.takeOff(s.id, mine()!, x.name); }
    else if (everyone) await servers.setSeen(x.name, 'servers', {servers: [...new Set([...servers_(own, x.name), s.id])]});
    else await servers.showIn(s.id, x.name);
    await again();
  };
  const choose = h('button', {type: 'button', class: 'chooser', 'aria-haspopup': 'menu', 'aria-expanded': 'false', 'aria-label': t('Who sees {name}', {name: x.name})}, word[now], mark('down')) as HTMLButtonElement;
  const at = h('div', {class: 'line'});
  choose.addEventListener('click', () => openMenu(at, t('Who sees {name}', {name: x.name}), (['none', 'members', ...(s.address ? ['everyone' as const] : [])] as const).map((w) => ({
    word: word[w], checked: w === now, stay: w === 'everyone' && w !== now, deed: w,
    go: (m) => { if (w === now) return; if (w === 'everyone') m.ask({says: [t('Anyone can read it as {name}, as it was last submitted. Your name is not shown.', {name: shownAs(`${s.address}:${x.name}`)})], verb: t('Show'), gone: false, act: () => to(w)});
      else void to(w).catch((e: unknown) => { failed.textContent = errorText(e); }); },
  })), {key: choose}));
  at.append(h('span', {class: 'line-name'}, shown ? see(x.name, () => ways.seeRepo(shown)) : h('b', {}, x.name)), h('span', {class: 'line-said'}, choose), failed);
  return at;
}
const servers_ = (own: servers.RepoSeen[], name: string) => own.find((y) => y.name === name)?.servers.map((y) => y.id) ?? [];
function see(name: string, go: () => void) {
  const b = h('button', {type: 'button', class: 'leads'}, h('b', {}, name));
  b.addEventListener('click', go);
  return b;
}

function othersRepo(s: servers.Server, r: servers.ShownRepo, ways: MemberWays, again: () => Promise<void>): HTMLElement {
  return line(see(r.name, () => ways.seeRepo(r)), r.as ? t('Everyone') : t('Members'), s.owner ? {name: r.name, lines: () => [{word: t('Remove'), deed: 'remove', stay: true, gone: true,
    go: (m) => m.ask({says: [t('{name} is no longer shown here. Only {who} can show it again.', {name: r.name, who: named(r.owner)})], verb: t('Remove'),
      act: async () => { await servers.takeOff(s.id, r.owner || r.ownerId || '', r.name); await again(); }})}]} : null, named(r.owner));
}

// ---- a thread's guests: any of its people hands someone a link, for one person, shown only as it is made ----

function guests(b: servers.BoardRef): HTMLElement {
  const rows = h('div', {class: 'lines'}), made = h('div', {class: 'guest-link', role: 'status'}), failed = h('p', {class: 'failed', role: 'alert'});
  const read = async () => {
    const {invites, guests: in_} = await servers.guestsOf(b.id);
    rows.replaceChildren(
      ...in_.map((g) => line(h('b', {}, g.name), t('Guest'), g.mayRemove ? {name: g.name, lines: () => [{word: t('Remove'), deed: 'remove', stay: true, gone: true,
        go: (m) => m.ask({says: [t('{name} can no longer write in {thread}, and what they wrote goes.', {name: g.name, thread: b.name})], verb: t('Remove'), act: async () => { await servers.removeGuest(b.id, g.id); await read(); }})}]} : null,
      t('Invited by {who}', {who: named(g.by)}))),
      ...invites.map((x) => line(t('A link not used yet'), t('until {date}', {date: day(x.until)}), x.mayRevoke ? {name: t('the link by {who}', {who: named(x.by)}), lines: () => [{word: t('Withdraw'), deed: 'revoke', stay: true, gone: true,
        go: (m) => m.ask({says: [t('The link stops working.')], verb: t('Withdraw'), act: async () => { await servers.revokeInvite(b.id, x.id); await read(); }})}]} : null, t('Invited by {who}', {who: named(x.by)}))));
  };
  const ask = h('button', {type: 'button', class: 'line-next'}, t('Invite a guest…')) as HTMLButtonElement;
  ask.addEventListener('click', async () => {
    ask.disabled = true;
    failed.textContent = '';
    try {
      const got = await servers.invite(b.id);
      const copy = key(t('Copy'));
      copying(copy, got.link);
      made.replaceChildren(h('p', {class: 'mono guest-url'}, got.link), h('p', {class: 'muted'}, t('For one person, until {date}. It is shown only now.', {date: day(got.until)})), h('div', {class: 'keys'}, copy));
      await read();
      copy.focus({preventScroll: true});
    } catch (e) { failed.textContent = errorText(e); }
    ask.disabled = false;
  });
  void read().catch((e: unknown) => { failed.textContent = errorText(e); });
  return slip(t('Guests in {thread}', {thread: b.name}), rows, h('div', {class: 'line'}, ask), made, failed);
}

// ---- the server itself ----

/** Leaving it, which cannot be undone by oneself, is asked; deleting it can, for a while, and is done at once. */
function ending(s: servers.Server, ways: MemberWays, people: () => servers.Person[], mine: () => string | null): HTMLElement {
  const failed = h('p', {class: 'failed', role: 'alert'});
  const leave = key(t('Leave')), gone = s.owner ? key(t('Delete')) : null;
  leave.addEventListener('click', () => {
    const me = mine();
    if (!me) return;
    const end = servers.ending(s, people(), me);
    openMenu(leave, t('Leave'), []).ask({says: [end.last ? t('No one else is in it, so it is deleted.') : end.heir ? t('It becomes {who}’s. You come back only if someone adds you.', {who: named(end.heir)}) : t('You come back only if someone adds you.')],
      verb: t('Leave'), act: async () => { await servers.removePerson(s.id, me); ways.left(); }});
  });
  gone?.addEventListener('click', async () => {
    gone.disabled = true;
    failed.textContent = '';
    try { await servers.removeServer(s.id); ways.deleted(); } catch (e) { gone.disabled = false; failed.textContent = errorText(e); }
  });
  return slip(t('This server'), h('p', {}, t('Invite code {code}', {code: s.code})), h('div', {class: 'keys'}, leave, gone), failed);
}
