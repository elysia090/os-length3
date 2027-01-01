import {mark} from '../../ui/icons.ts';
import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {RemoteError} from '../../../api/errors.ts';
import {every} from '../../../api/runs.ts';
import {errorText} from '../../../api/errors.ts';
import {connection} from '../../../shipto/connection.ts';
import {boardNew, news, sawBoard} from '../../../shipto/news.ts';
import {shown as named} from '../../../shipto/inbox.ts';
import * as servers from '../../../shipto/servers.ts';
import {Drafts} from '../../../home/drafts.ts';
import * as todo from '../../../home/todo.ts';
import {wrong} from '../kit/common.ts';
import {todoList, type TodoList} from '../kit/todo-list.ts';
import {writeSlip} from '../kit/write-slip.ts';
import type {Context} from '../kit/context.ts';
import {key, type Here, type Shown} from './parts.ts';
import {postNow, timeline} from './talk.ts';

/** How often what others did to its things to do is looked for, while the page is in view. */
const EVERY = 15_000;

let drafts: {whose: string; kept: Drafts} | null = null;
/** What is half written, by thread: this account's own. */
function draftsOf() {
  const whose = connection()?.user ?? '';
  if (drafts?.whose !== whose) drafts = {whose, kept: new Drafts(`server.${whose}`)};
  return drafts.kept;
}

export interface ThreadWays {
  ctx: Context;
  signIn(): void;
  members(): void;
  thread(id: string): void;
  /** In as a guest, or no longer: who one writes as has changed. */
  again(): void;
}

/** A thread: its name, what was said a paper a day, the slip to write on, and beside them what is to be done and what is new elsewhere. */
export function thread(b: Shown, here: Here, ways: ThreadWays): {nodes: Node[]; field: HTMLElement | null; news(): void; stop(): void} {
  const head = h('h2', {class: 'head room-head', id: 'thread-name'}, b.name);
  const people = h('button', {type: 'button', class: 'room-people', hidden: ''}) as HTMLButtonElement;
  people.addEventListener('click', () => ways.members());
  if (here.serverId && b.member) void servers.people(here.serverId).then((all) => {
    const names = all.map((p) => named(p.address).split('@')[0]);
    people.textContent = names.length > 6 ? t('{names} and {n} more', {names: names.slice(0, 5).join(', '), n: names.length - 5}) : names.join(', ');
    people.hidden = !names.length;
  }, () => {});
  const scroller = h('section', {class: 'talk-scroll', tabindex: '-1', 'aria-labelledby': 'thread-name'});
  const failed = h('p', {class: 'failed', role: 'alert'});
  let list: TodoList | null = null, items: todo.Todo[] = [];
  const toDo = (text: string) => {
    items = todo.add(items, text.split('\n')[0]!);
    list?.update(items);
    void keeper?.save(todo.persisted(items)).catch((e: unknown) => { failed.textContent = errorText(e); });
  };
  let keeper: ReturnType<typeof servers.todoKeeper> | null = null;
  const reading = timeline(scroller, b.id, b.member, {ctx: ways.ctx, ...(b.member ? {toDo} : {})}, b.member ? (post) => void sawBoard(b.id, post) : undefined);
  scroller.append(reading.root);
  const write = writer(b, ways);

  const tasks = h('section', {class: 'slip to-do', 'aria-labelledby': 'to-do-title', hidden: ''}, h('h3', {id: 'to-do-title'}, t('To do')));
  // Where it would stand over the talk (narrow.css) only its heading does, until it is pressed.
  const unfold = h('button', {type: 'button', class: 'to-do-key', 'aria-expanded': 'false'}, t('To do'), mark('down'));
  unfold.addEventListener('click', () => { const on = tasks.toggleAttribute('data-open'); unfold.setAttribute('aria-expanded', String(on)); });
  tasks.append(unfold);
  const beside = h('div', {class: 'room-beside'}, tasks);
  void servers.todos(b.id, b.member).then((first) => {
    if (!tasks.isConnected || !b.member && !first.length) return;
    items = first;
    if (b.member) keeper = servers.todoKeeper(b.id, first, {trouble: (why) => { failed.textContent = `${t('Not saved yet.')} ${why}`; }});
    list = todoList(first, async (kept) => { items = kept; await keeper?.save(kept); }, {readOnly: !b.member, failed: (why) => { failed.textContent = why && `${t('Not saved.')} ${why}`; }});
    tasks.append(list.element, failed);
    tasks.hidden = false;
    let seen = JSON.stringify(first);
    every(EVERY, async () => {
      if (keeper && !keeper.idle()) return;
      const now = await servers.todos(b.id, b.member).catch(() => null);
      if (!now || keeper && !keeper.idle() || JSON.stringify(now) === seen) return;
      seen = JSON.stringify(now);
      keeper?.took(now);
      items = now;
      list!.update(now);
    }, {alive: () => tasks.isConnected, paced: true});
  }, (e: unknown) => { tasks.append(failed); failed.textContent = errorText(e); tasks.hidden = false; });

  /** The server's other threads with something not read here: its last words, and the way there. */
  const others = new Map<string, {post: string; slip: HTMLElement}>();
  const heard = () => {
    const room = b.member ? here.shown.filter((x) => x.id !== b.id && boardNew(x.id)) : [];
    for (const [id, x] of others) if (!room.some((r) => r.id === id)) { x.slip.remove(); others.delete(id); }
    for (const x of room) {
      const at = news().boards.find((n) => n.id === x.id)!;
      if (others.get(x.id)?.post === at.post) continue;
      void servers.newer(x.id, true, at.seen || '0'.repeat(at.post.length), 100).then(({posts, more}) => {
        const theirs = posts.filter((p) => !p.mine);
        if (!beside.isConnected || !theirs.length || (others.get(x.id)?.post ?? '') > at.post) return;
        const slip = h('button', {type: 'button', class: 'slip elsewhere'},
          h('span', {class: 'elsewhere-head'}, h('b', {}, x.name), h('b', {class: 'talk-new'}, t('{n} new', {n: more ? `${theirs.length}+` : theirs.length}))),
          ...theirs.slice(-2).map((p) => h('span', {class: 'elsewhere-line'}, h('span', {class: 'elsewhere-words'}, p.body.split('\n')[0]!), h('span', {class: 'muted'}, named(p.by).split('@')[0]!))));
        slip.addEventListener('click', () => ways.thread(x.id));
        others.get(x.id)?.slip.remove();
        others.set(x.id, {post: at.post, slip});
        beside.append(slip);
      }, () => {});
    }
  };
  queueMicrotask(heard);
  return {nodes: [head, people, h('div', {class: 'room-talk'}, scroller, write.element), beside], field: write.field, news: heard, stop: () => reading.stop()};
}

/** What stands at the talk's foot: the slip to write on, for who may; for one with an invitation, the name to write as; else who writes here. */
function writer(b: Shown, ways: ThreadWays): {element: HTMLElement; field: HTMLElement | null} {
  const guest = !b.member && b.guests ? servers.guestOf(b.id) : null, held = servers.heldInvite();
  /** Removed, or the time ran out (the Remote says 403): the slip gives way. */
  const noLonger = (e: unknown) => { if (guest && e instanceof RemoteError && e.status === 403) { servers.forgetGuest(b.id); ways.again(); } };
  if (guest) void servers.guestStill(b.id, guest.token).catch(noLonger);
  if (b.member || guest) {
    const at = `${guest ? 'guest:' : ''}${b.id}`, kept = draftsOf();
    return writeSlip({says: guest ? t('Write as {name}…', {name: guest.as}) : t('Write in {thread}', {thread: b.name}), label: t('Write in {thread}', {thread: b.name}), most: servers.LIMIT,
      draft: {get: () => kept.get(at), set: (text) => kept.set(at, text)},
      send: async (text) => { try { await postNow(b.id, text, guest?.token); } catch (e) { noLonger(e); throw e; } }});
  }
  if (b.guests && held?.board === b.id) return joinAs(b, held.code, ways);
  const in_ = !connection() ? key(t('Sign in')) : null;
  in_?.addEventListener('click', () => ways.signIn());
  return {element: h('div', {class: 'write slip'}, h('p', {}, b.guests ? t('Members and their guests write here.') : t('Members write here.')), in_), field: null};
}

/** Come by an invitation: the name one will write as, and then the slip. */
function joinAs(b: Shown, code: string, ways: ThreadWays) {
  const name = h('input', {class: 'line-in', maxlength: '32', placeholder: t('Your name here'), 'aria-label': t('Your name here'), autocomplete: 'nickname'}) as HTMLInputElement;
  const join = key(t('Join'), 'go'), error = h('p', {class: 'failed', role: 'alert'});
  const go = async () => {
    if (!name.value.trim() || join.disabled) { name.focus(); return; }
    join.disabled = true;
    error.textContent = '';
    try { await servers.guestJoin(b, code, name.value); ways.again(); } catch (e) {
      join.disabled = false;
      wrong(name, error.textContent = errorText(e));
      // An invitation that opens nothing is let go: asking again with it cannot help.
      if (e instanceof RemoteError && e.status === 403) { servers.dropInvite(); name.disabled = join.disabled = true; }
    }
  };
  join.addEventListener('click', () => void go());
  name.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); void go(); } });
  return {element: h('div', {class: 'write slip join'}, name, join, error), field: name};
}
