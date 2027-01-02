import {h} from '../../ui/dom.ts';
import type {Server} from '../../../shipto/servers.ts';

// What Server's parts share: what is held on screen, and where one was last.

/** Where Server was last, or is to open next: a server and its thread, or a thread alone (one written in as a guest). */
export interface At { server?: string; board?: string; making?: boolean }
const AT = 'why.server.at';
export function remembered(): At {
  try { return JSON.parse(localStorage.getItem(AT) ?? '{}') as At; } catch { return {}; }
}
/** Server opens at `at` next (pages that lead to a server or a thread say where, then go to Server). */
export function remember(at: At) {
  try { localStorage.setItem(AT, JSON.stringify(at)); } catch { /* a convenience */ }
}

/** A thread as Server holds it: whose it is to write in. */
export interface Shown { id: string; name: string; member: boolean; guests: boolean; server: string }

/** What is on screen. view.ts keeps it, and the parts it draws read it as it is when they need it. */
export interface Here {
  readonly signedIn: boolean;
  /** The servers one is in. */
  list: Server[];
  /** The server chosen, if one is. */
  serverId: string | null;
  /** Its threads, in order; or those open to everyone; or one alone. */
  shown: Shown[];
  /** The thread in hand, by its id. */
  board: string | null;
}

/** The server chosen, as the list has it. */
export const current = (here: Here) => here.list.find((s) => s.id === here.serverId) ?? null;

export const key = (word: string, kind = '') => h('button', {type: 'button', class: `key ${kind}`.trim()}, word) as HTMLButtonElement;
export const leads = (word: string) => h('button', {type: 'button', class: 'leads'}, word) as HTMLButtonElement;
