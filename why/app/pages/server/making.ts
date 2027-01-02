import {h} from '../../ui/dom.ts';
import {day} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {errorText, RemoteError} from '../../../api/errors.ts';
import * as servers from '../../../shipto/servers.ts';
import {nameIn, writeName} from '../kit/name-in.ts';
import {planRefused} from '../kit/plan-gate.ts';
import {current, leads, type Here} from './parts.ts';

/** A name as one on this Remote can be: Trip is trip. */
const slug = (v: string) => v.toLowerCase().normalize('NFKD').replace(/[^a-z0-9._-]+/g, '-').replace(/^[-._]+|[-._]+$/g, '').slice(0, 24).replace(/[-._]+$/, '');

/** A server called `name`. What it is called in links is the whole Remote's, so one that is another's is numbered. */
async function makeCalled(name: string): Promise<servers.Server> {
  const plain = slug(name), at = plain.length > 1 ? plain : 'server';
  const ends = ['', '-2', '-3', `-${crypto.randomUUID().slice(0, 6)}`];
  for (const [i, end] of ends.entries()) {
    try { return await servers.makeServer(name, at + end); } catch (e) {
      if (i === ends.length - 1 || !(e instanceof RemoteError && e.status === 409)) throw e;
    }
  }
  throw new Error(name);
}

/** The name of what is being made, written where it will stand; `focus` puts the keyboard there once it is on the page. */
function naming(label: string, ghost: string, keep: (name: string) => Promise<unknown>, back: () => void,
  said = (_error: unknown, reason: string): Node => h('p', {class: 'failed'}, reason)) {
  const why = h('div', {class: 'room-said', role: 'alert'});
  const field = nameIn('', {label, ghost, keep, back, refused: (reason, error) => why.replaceChildren(...(reason ? [said(error, reason)] : []))});
  return {head: h('h2', {class: 'head room-head'}, field), why, focus: () => writeName(field)};
}

/** A server: its name is all it takes. */
export function newServer(ways: {made(s: servers.Server): void; back(): void; broughtBack(id: string): Promise<void>; plan(): void}): {nodes: Node[]; focus(): void} {
  const it = naming(t('Name of the new server'), t('New server'), async (name) => { ways.made(await makeCalled(name)); }, ways.back,
    (e, reason) => planRefused(e, ways.plan) ?? h('p', {class: 'failed'}, reason));
  const held = h('div', {class: 'room-held'});
  void servers.goneServers().then((all) => held.replaceChildren(...all.map((g) => {
    const back = leads(t('Put {name} back', {name: g.name}));
    back.addEventListener('click', async () => {
      back.disabled = true;
      try { await servers.bringBack(g.id); await ways.broughtBack(g.id); } catch (e) { back.disabled = false; line.append(h('span', {class: 'failed'}, ` ${errorText(e)}`)); }
    });
    const line = h('p', {}, back, h('span', {class: 'muted'}, ` ${t('until {date}', {date: day(g.until)})}`));
    return line;
  })), () => {});
  return {nodes: [it.head, h('div', {class: 'room-making'}, it.why, h('p', {}, t('A server is a place for a few people: threads, things to do and the repos you show them.')), held)], focus: it.focus};
}

/** A thread: its name, and it is there to write in. */
export function newThread(here: Here, ways: {made(id: string): void; back(): void}): {nodes: Node[]; focus(): void} {
  const room = current(here)!;
  const it = naming(t('Name of the new thread'), t('New thread'), async (name) => {
    if (room.boards.some((b) => !b.gone && b.name.trim().toLowerCase() === name.toLowerCase())) throw new Error(t('There is a “{name}” already.', {name}));
    const b = await servers.makeBoard(room.id, name);
    if (!room.boards.some((x) => x.id === b.id)) room.boards.push(b);
    ways.made(b.id);
  }, ways.back);
  return {nodes: [it.head, h('div', {class: 'room-making'}, it.why), h('div', {class: 'room-talk'}, h('div', {class: 'talk-scroll'}), h('div', {class: 'write slip mine', 'aria-hidden': 'true'}, h('span', {class: 'muted'}, t('Write…'))))], focus: it.focus};
}
