import {errorText} from '../../../api/errors.ts';
import {kindOf} from '../../../repo/text.ts';
import {json} from '../../../shipto/connection.ts';
import * as inbox from '../../../shipto/inbox.ts';
import type {Server} from '../../../shipto/servers.ts';
import {dateFormat} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {h} from '../../ui/dom.ts';
import type {Context} from '../kit/context.ts';
import {said} from '../kit/said.ts';
import {writeSlip, type WriteSlip} from '../kit/write-slip.ts';
import type {InboxPapers} from './papers.ts';

const CLOCK: Intl.DateTimeFormatOptions = {hour: 'numeric', minute: '2-digit', hourCycle: 'h23'};
const DAY: Intl.DateTimeFormatOptions = {weekday: 'long', month: 'long', day: 'numeric'};
const dayOf = (ms: number) => new Date(ms).setHours(0, 0, 0, 0);
function dayName(day: number) {
  const today = dayOf(Date.now()), before = new Date(today);
  before.setDate(before.getDate() - 1);
  return day === today ? t('Today') : day === before.getTime() ? t('Yesterday') : dateFormat(DAY).format(day);
}
const kindName = (k: inbox.Kind) => ({message: '', review: t('To review'), question: t('A question'), run: t('A run failed')})[k];

/** What is written, as it is sent: "review: …" and "question: …" are of their kind, and a path to an issue is what it is about. */
export function written(text: string): {kind: inbox.Kind; body: string; target: inbox.Target} {
  const {kind, title} = kindOf(text);
  const k = (kind ?? '').toLowerCase();
  const type: inbox.Kind = k === 'review' ? 'review' : k === 'question' ? 'question' : 'message';
  const at = /\/root\/([A-Za-z0-9][A-Za-z0-9._-]*)(?:\/issue\/([A-Za-z0-9._-]+\.md))?/.exec(text);
  return {kind: type, body: type === 'message' ? text.trim() : title, target: at ? {repo: at[1], ...(at[2] ? {issue: at[2]} : {})} : {}};
}

export interface ConversationWays {
  ctx: Context;
  address: string;
  name: string;
  /** One's own username. */
  mine: string;
  thread: Awaited<ReturnType<typeof inbox.thread>>;
  papers: InboxPapers;
  /** Still the one on the page. */
  active(): boolean;
  /** Something was said or answered: the index follows. */
  changed(): void;
  read(time: number): void;
  answer(state: 'accepted' | 'blocked'): Promise<void>;
  /** Drawn again: what stands between the two changed. */
  again(): void;
}
export interface ConversationView {
  nodes: Node[];
  field: HTMLElement | null;
  refresh(th: inbox.Thread): Promise<void>;
  stop(): void;
}

/** A conversation: their slips down the left, one's own down the right, and the one to write on where the next will stand. */
export function conversation(o: ConversationWays): ConversationView {
  const {ctx, address, thread, papers, active} = o;
  const on = new inbox.Conversation();
  const heading = h('h2', {class: 'head large letters-head'}, o.name);
  const shown = inbox.shown(address);
  const here = h('p', {class: 'room-people', role: 'status'});
  let connected = false;
  const sayHere = () => { here.textContent = [heading.textContent === shown ? '' : shown, connected ? t('Here now') : ''].filter(Boolean).join(', '); };
  const list = h('div', {class: 'letters', tabindex: '-1', 'aria-label': t('Conversation with {who}', {who: o.name})});
  const days = new Map<number, HTMLElement>();
  let live: inbox.Live | null = null, more = 0, state = thread.state;

  let mine: Promise<Server[]> | null = null;
  /** The way into a server a message is about, once it is known that one is in it. */
  function serverKey(id: string) {
    const go = h('button', {type: 'button', class: 'key', hidden: ''}, t('Open'));
    void (mine ??= json<Server[]>('/v1/servers').finally(() => { mine = null; })).then((all) => {
      if (!all.some((x) => x.id === id)) return;
      go.hidden = false;
      go.addEventListener('click', () => void ctx.go('server', [id]));
    }, () => {});
    return go;
  }

  function slip(m: inbox.Message) {
    const time = h('time', {datetime: new Date(m.time).toISOString()}, dateFormat(CLOCK).format(m.time));
    const noticed = m.live ? null : inbox.noticeWords(m.target, m.mine, heading.textContent!);
    const body = h('div', {class: 'letter-words'}, m.type === 'message' ? null : h('b', {class: 'letter-kind'}, kindName(m.type)), noticed ? null : h('p', {}, ...said(ctx, m.body)));
    const element = h('article', {class: `letter slip${m.mine ? ' mine' : ''}`, 'data-time': String(m.time)}, body, time);
    const at = inbox.placeOf(m.target);
    if (at) {
      const go = h('button', {type: 'button', class: 'leads'}, at.issue ? t('{issue} in {repo}', {issue: at.issue.replace(/\.md$/, ''), repo: at.repo}) : at.repo);
      go.addEventListener('click', () => void ctx.go('git', [at.repo, ...(at.issue ? [at.issue] : [])]));
      body.append(go);
    } else if (typeof m.target.server === 'string') {
      const name = typeof m.target.name === 'string' ? m.target.name : '';
      element.append(h('div', {class: 'letter-about'}, h('p', {}, name ? h('b', {}, name) : null, noticed ? h('span', {}, noticed) : null), serverKey(m.target.server)));
    }
    return element;
  }

  const atFoot = () => list.scrollHeight - list.scrollTop - list.clientHeight < 3;
  function append(all: readonly inbox.Message[], stay = false) {
    if (!all.length) return;
    const foot = stay || atFoot();
    for (const m of all) {
      const day = dayOf(m.time);
      let group = days.get(day);
      if (!group) {
        group = h('section', {class: 'letters-day', 'data-day': String(day)}, h('h3', {}, dayName(day)));
        days.set(day, group);
        list.insertBefore(group, [...list.querySelectorAll<HTMLElement>('.letters-day')].find((el) => Number(el.dataset.day) > day) ?? null);
      }
      // A message heard directly and its copy from the Remote need not arrive in order.
      let after = group.lastElementChild;
      while (after?.matches('.letter') && Number((after as HTMLElement).dataset.time) > m.time) after = after.previousElementSibling;
      after!.after(slip(m));
      // Answered: it is no request now.
      if (!m.mine) write?.say('');
    }
    room();
    if (foot) list.scrollTop = list.scrollHeight;
  }
  const unread = (all: readonly inbox.Message[]) => { if (all.some((m) => !m.mine && !m.read)) o.read(Math.max(...all.map((m) => m.time))); };

  function listen() {
    if (live || typeof RTCPeerConnection === 'undefined') return;
    live = new inbox.Live(o.mine, address, (m) => {
      if (!active() || !on.have(m)) return;
      append([m]);
      if (!m.mine) o.read(m.time);
    }, (is) => { connected = is; sayHere(); });
    live.start(active);
  }

  /** The foot, where one answers. */
  const foot = h('div', {class: 'letters-foot'});
  let write: WriteSlip | null = null;
  if (state === 'blocked') {
    const key = h('button', {type: 'button', class: 'key'}, t('Unblock')) as HTMLButtonElement;
    asks(key, async () => { await inbox.setContact(address, 'none'); o.again(); }, h('div', {class: 'slip'}, h('p', {}, t('You blocked {who}.', {who: o.name})), h('div', {class: 'keys'}, key)));
  } else if (state === 'request' && thread.messages.some((m) => !m.mine)) {
    const yes = h('button', {type: 'button', class: 'key go'}, t('Accept')) as HTMLButtonElement, no = h('button', {type: 'button', class: 'key'}, t('Block')) as HTMLButtonElement;
    const ask = h('div', {class: 'slip', role: 'group'}, h('p', {}, t('You have not talked with {who} before. Accepted, you can answer, and you join what they asked you into.', {who: o.name})), h('div', {class: 'keys'}, yes, no));
    asks(yes, () => o.answer('accepted'), ask);
    asks(no, () => o.answer('blocked'), ask);
  } else {
    write = writeSlip({says: thread.messages.length ? t('Reply to {who}', {who: o.name}) : t('Write to {who}', {who: o.name}), label: t('Write to {who}', {who: o.name}), most: 4000,
      draft: {get: () => papers.drafts.get(address), set: (text) => papers.drafts.set(address, text)},
      send: async (words) => {
        const {kind, body, target} = written(words);
        const r = await inbox.send(address, body, kind, target);
        const m: inbox.Message = {id: r.id, mine: true, type: kind, target, body, time: Date.now(), read: false};
        live?.say(m);
        o.changed();
        if (!active()) return;
        state = 'contact';
        if (on.have(m)) append([m], true);
        if (r.request) write!.say(t('{who} sees it among their requests.', {who: o.name}));
      }});
    foot.append(write.element);
  }
  function asks(key: HTMLButtonElement, act: () => Promise<unknown>, ask: HTMLElement) {
    if (!ask.isConnected) foot.append(ask);
    key.addEventListener('click', async () => {
      const keys = ask.querySelectorAll('button');
      ask.querySelector('.failed')?.remove();
      for (const k of keys) k.disabled = true;
      try { await act(); } catch (e) { for (const k of keys) k.disabled = false; ask.append(h('p', {class: 'failed', role: 'alert'}, errorText(e))); key.focus({preventScroll: true}); }
    });
  }
  /** The slip one writes on is where the next of one's own would be: half a cell up beside the last if that is theirs, under it if it is one's own. */
  function room() {
    const last = list.querySelector<HTMLElement>('.letters-day:last-child > .letter:last-child'), gap = last?.matches('.mine') ? 24 : -12;
    list.style.paddingBlockEnd = `${8 + foot.offsetHeight + gap}px`;
    // Short, the talk begins at the top and the slip one writes on follows it; long, both stand at the foot.
    const top = last && list.scrollHeight <= list.clientHeight ? list.offsetTop + last.offsetTop + last.offsetHeight + gap : null;
    foot.style.insetBlock = top === null ? '' : `${top}px auto`;
  }
  const sized = new ResizeObserver(() => { const at = atFoot(); room(); if (at) list.scrollTop = list.scrollHeight; });
  sized.observe(foot);
  sized.observe(list);
  let placed = false;
  const first = new ResizeObserver(() => {
    if (placed || !list.clientHeight) return;
    placed = true;
    first.disconnect();
    room();
    list.scrollTop = papers.scroll.get(address) ?? list.scrollHeight;
  });
  first.observe(list);

  append(on.took(thread.messages));
  sayHere();
  // Seeing a request clears what is unread, not the asking.
  unread(thread.messages);
  if (thread.mutual) listen();
  return {
    nodes: [heading, here, list, foot],
    field: write?.field ?? null,
    async refresh(row) {
      const name = row.name || shown;
      if (name !== heading.textContent) { heading.textContent = name; sayHere(); }
      if (row.state !== state) { o.again(); return; }
      if (!on.behind(row)) return;
      const at = ++more, next = await inbox.thread(address).catch(() => null);
      if (!next || !active() || at !== more) return;
      if (next.state !== state) { o.again(); return; }
      append(on.took(next.messages));
      unread(next.messages);
      if (next.mutual) listen();
    },
    stop() {
      if (placed) { if (atFoot()) papers.scroll.delete(address); else papers.scroll.set(address, list.scrollTop); }
      sized.disconnect();
      live?.stop();
      live = null;
    },
  };
}
