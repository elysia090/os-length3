// The core in a browser: the same Rust the app runs (why/api/), built for the web and run in a
// worker of this tab (api/worker.ts) over files this browser keeps. A page asks it what the app asks
// through Tauri, by name with JSON; the answers come back in the order asked. What is asked in one go
// (one turn of the page: a list read with Promise.all) goes to the worker as one message and comes back
// as one, so a hundred files read cost the page one trip to the worker and back, not a hundred, each
// waiting its turn behind whatever the page is drawing.
//
// While the worker waits on the Remote (a sync, a push: the core asks it synchronously, and the worker does nothing
// else meanwhile, a few hundred milliseconds to seconds), what only reads this device's files (a file opened, the
// tree, a search) is asked of a second worker instead, the tab's reader (api/worker.ts), over the same files as
// they are kept, so it does not wait for the Remote. What is written always goes to the one worker, in order.

import {coreWorker} from './spawn.ts';
import type {CapturedRepoView, RepoViewRevision} from './repo-capture.ts';

/** What the core answers (why/api/mod.rs answer): a value, or why not; a refusal of the Remote's says its status and detail. */
export type Answer = {ok: unknown} | {error: string; status?: number; detail?: Record<string, unknown>};
export type Ask = (name: string, args: Record<string, unknown>) => Promise<Answer>;

let worker: Worker | null = null;
// The page can hear of a kept change before its Worker hears the same notice.
let primaryBehind = false;
/** This tab, as its worker's word that it wrote names it. */
const tab = Math.random().toString(36).slice(2);
let next = 1;
const waiting = new Map<number, {resolve(v: Answer): void; reject(e: Error): void}>();
const heard = new Set<(paths: string[]) => void>();

/** What the core is told about where it runs: its files, the Remote, this device's name (a page has no host name). */
let environment: Record<string, string> = {WHY_HOME: '/data', WHY_DEVICE: deviceOf(globalThis.navigator?.userAgent ?? '')};

/** This device in words a file's name can carry ("Chrome Linux"): what a file both sides changed is kept beside under. */
function deviceOf(ua: string): string {
  const os = /iPhone|iPad/.test(ua) ? 'iOS' : /Android/.test(ua) ? 'Android' : /Mac OS X/.test(ua) ? 'macOS' : /Windows/.test(ua) ? 'Windows' : /Linux/.test(ua) ? 'Linux' : '';
  const browser = /Edg\//.test(ua) ? 'Edge' : /Chrome\//.test(ua) ? 'Chrome' : /Firefox\//.test(ua) ? 'Firefox' : /Safari\//.test(ua) ? 'Safari' : '';
  return [browser, os].filter(Boolean).join(' ') || 'browser';
}

/** Tell the core where it runs before its first answer (and again when it changes). */
export function setEnvironment(env: Record<string, string>) {
  environment = {...environment, ...env};
  // After what was asked before it, as it was asked before it.
  send();
  if (worker) try { worker.postMessage({id: next++, env: environment}); } catch (e) { losePrimary(worker, errorOf(e)); }
  if (reader) try { reader.postMessage({id: next++, env: environment}); } catch { loseReader(reader); }
}

type Call = {id: number; name: string; args: Record<string, unknown>};
/** What was asked in this turn of the page and not sent yet: of the worker, and of the reader. */
let queued: Call[] = [];
let toRead: Call[] = [];
/** Send what is asked so far: alone as itself, more as one batch (api/worker.ts answers a batch in one message). */
function send() {
  const q = queued, r = toRead;
  queued = [];
  toRead = [];
  const w = worker;
  if (!w) return; // A host error rejected and withdrew this generation's queues.
  if (q.length) post(w, q);
  if (r.length) {
    const target = readerOf();
    if (target) for (const call of r) reading.set(call.id, call);
    post(target ?? w, r);
  }
}
const errorOf = (e: unknown) => e instanceof Error ? e : new Error(String(e));
function take(id: number) {
  remote.delete(id);
  writing.delete(id);
  stateWrites.delete(id);
  reading.delete(id);
  const p = waiting.get(id);
  waiting.delete(id);
  return p;
}
function post(port: Worker, calls: Call[]) {
  const packet = calls.length === 1 ? calls[0] : {batch: calls};
  const refresh = primaryBehind && port === worker;
  try {
    // The port orders this refresh with the requests the notification causes, without another message.
    port.postMessage(refresh ? {...packet, refresh: true} : packet);
    if (refresh) primaryBehind = false;
  } catch (e) {
    // A batch that could not be cloned never left this page; it is not replayed.
    const why = errorOf(e);
    for (const {id} of calls) take(id)?.reject(why);
  }
}

/** What only reads this device's files (api/worker.ts READS, less what may ask the Remote): the reader may answer it. */
const ANYWHERE = new Set(['repo_list', 'repo_names', 'repo_tree', 'repo_kind', 'repo_read', 'repo_bytes', 'state_get']);
/** What may wait on the Remote: while one is asked of the worker, what only reads goes to the reader. */
const REMOTE = /^(sync_repo|repo_fetch|home_sync|remote_(?!status$)|history_(push|submit|submit_at|reset|log|line_log|line_diff_at|main_changes|cut)$|change_|changes_list$|work_(lines|start|switch|standings|state)$|issue_commit$|issues_settle$|plan_page$|app_page$)/;
/** Outstanding calls that may wait on the Remote. */
const remote = new Set<number>();
/**
 * The calls asked of the worker that write here (neither only reading nor asking the Remote): while one is not
 * answered, a read goes to the worker after it, as it was asked after it, so it reads what was written.
 */
const writing = new Set<number>();
/**
 * Those of them that write Home's state alone (state_set, its own files): a read of a repo is not held behind one, as
 * it reads none of it; only what reads that state is (state_get). Going to Forge saves where it stands as it asks for
 * the repo's files: behind a Remote call ahead of that save, the files had waited on the Remote too.
 */
const stateWrites = new Set<number>();
/** The tab's reader, made when first wanted; null once it could not start (the worker answers everything then). */
let reader: Worker | null | undefined;
/** What the reader was asked and has not answered: asked of the worker instead, should the reader stop. */
const reading = new Map<number, Call>();
type Reply = {id: number} & Answer;
function listen(port: Worker, current: () => Worker | null | undefined, lost: (why: Error) => void) {
  port.onmessage = (e: MessageEvent<Reply | {batch: Reply[]}>) => {
    if (current() !== port) return;
    for (const {id, ...answer} of 'batch' in e.data ? e.data.batch : [e.data]) take(id)?.resolve(answer as Answer);
  };
  port.onerror = e => { if (current() === port) lost(new Error(e.message || 'The core Worker stopped')); };
  port.onmessageerror = () => { if (current() === port) lost(new Error('The core Worker message could not be read')); };
}

function retire(port: Worker) {
  port.onmessage = port.onerror = port.onmessageerror = null;
  port.terminate();
}

function loseReader(port: Worker) {
  if (reader !== port) return;
  reader = null;
  retire(port);
  // Only read-only operations ever reach the reader. They may safely use the
  // live primary instead, but an old reply must not win that second delivery.
  const again = [...reading.values()];
  reading.clear();
  if (worker && again.length) post(worker, again);
}

function readerOf(): Worker | null {
  if (reader !== undefined) return reader;
  try {
    const r = reader = coreWorker();
    listen(r, () => reader, () => loseReader(r));
    r.postMessage({init: {env: environment, tab, reader: true}});
    return r;
  } catch {
    if (reader) retire(reader);
    return reader = null;
  }
}

function losePrimary(port: Worker, why: Error) {
  if (worker !== port) return;
  worker = null;
  primaryBehind = false; // A newly started primary has no warmed snapshot.
  retire(port);
  if (reader) retire(reader);
  reader = undefined;
  // A write already delivered may have committed. Reject the entire generation,
  // including unsent requests, rather than guessing or replaying any of it.
  queued = [];
  toRead = [];
  reading.clear();
  remote.clear();
  writing.clear();
  stateWrites.clear();
  sharing.clear();
  for (const p of waiting.values()) p.reject(why);
  waiting.clear();
}

let changes: BroadcastChannel | undefined;
function started(): Worker {
  if (worker) return worker;
  const w = worker = coreWorker();
  listen(w, () => worker, why => losePrimary(w, why));
  try { w.postMessage({init: {env: environment, tab}}); }
  catch (e) { losePrimary(w, errorOf(e)); throw e; }
  // One subscription belongs to the tab, not to each Worker generation.
  if (!changes && typeof BroadcastChannel === 'function') {
    try {
      changes = new BroadcastChannel('why-core');
      changes.onmessage = (e: MessageEvent<{from?: string; paths?: string[]}>) => {
        if (e.data?.from === tab) return;
        primaryBehind = true;
        sharing.clear();
        for (const fn of [...heard]) fn(e.data?.paths ?? []);
      };
    } catch { /* Cross-tab notifications are optional. */ }
  }
  return w;
}

/**
 * Start this tab's worker now, before anything is asked (start.ts, as the page's first script runs): it fetches and
 * compiles the core's module while the app's own code arrives. What the page tells it of where it runs after
 * (setEnvironment) reaches it before the first question, as every message does.
 */
export function start(): void { started(); }

/**
 * What only reads and changes nothing a read sees: asked again while the same is on its way (Home and its pane each
 * list the repos as they draw), it is answered by the one asked first, each asker given its own copy.
 */
const SHARED = new Set([...ANYWHERE, 'remote_status', 'agents', 'history_changes', 'history_changed']);
const sharing = new Map<string, Promise<Answer>>();

/** Ask the core in this tab's worker: sent once this turn of the page is done asking, with what else it asked. */
export const ask: Ask = (name, args) => {
  // Anything else may change what a read sees: a read asked after it is its own, never one asked before it.
  if (!SHARED.has(name)) { sharing.clear(); return asked(name, args); }
  const key = `${name}\n${JSON.stringify(args)}`;
  const was = sharing.get(key);
  if (was) return was.then((a) => structuredClone(a));
  const p = asked(name, args);
  sharing.set(key, p);
  const done = () => { if (sharing.get(key) === p) sharing.delete(key); };
  p.then(done, done);
  return p;
};

const asked: Ask = (name, args) => new Promise<Answer>((resolve, reject) => {
  started();
  const id = next++;
  waiting.set(id, {resolve, reject});
  // Only read, while the worker may be waiting on the Remote: the reader answers it.
  const held = name === 'state_get' ? writing.size : writing.size - stateWrites.size;
  if (remote.size && !held && reader !== null && ANYWHERE.has(name)) toRead.push({id, name, args});
  else {
    if (REMOTE.test(name)) remote.add(id); else if (!SHARED.has(name)) { writing.add(id); if (name === 'state_set') stateWrites.add(id); }
    queued.push({id, name, args});
  }
  if (queued.length + toRead.length === 1) queueMicrotask(send);
});

function askRepoView(request: {repoCapture: string} | {repoRevision: RepoViewRevision}): Promise<Answer> {
  const w = started();
  send();
  const id = next++;
  return new Promise((resolve, reject) => {
    waiting.set(id, {resolve, reject});
    try { w.postMessage({id, ...request}); }
    catch (error) { waiting.delete(id); reject(error); }
  });
}

/** One owned, readonly view from this tab's existing Core Worker, after already queued writes. */
export async function captureLocalRepo(repo: string): Promise<CapturedRepoView> {
  const reply = await askRepoView({repoCapture: repo});
  if ('ok' in reply) return reply.ok as CapturedRepoView;
  throw new Error(reply.error);
}

/** Fresh comparison in the same owning Core, after already queued writes. Not a promise about later commits. */
export async function localRepoRevisionIsCurrent(revision: RepoViewRevision): Promise<boolean> {
  const reply = await askRepoView({repoRevision: revision});
  if ('ok' in reply) return reply.ok === true;
  throw new Error(reply.error);
}

/** Hear another tab's core change what is kept: the paths it wrote or removed, as the core names them. */
export function onElsewhere(fn: (paths: string[]) => void): () => void { heard.add(fn); return () => heard.delete(fn); }

/** Where the core keeps the repos and Home's state, as it names them (its WHY_HOME). */
export const home = () => environment.WHY_HOME;
