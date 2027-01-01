import type {BrowserContext, Page} from '@playwright/test';
import {App} from '../app.ts';

// The page's own store, held or refused at its door: put in before the page's code, so the app knows nothing of it. One
// call can be held until the test lets it through or refuses it, and the store can be written to as another tab does.

type Name = 'repo_write' | 'repo_put' | 'repo_read' | 'repo_bytes' | 'repo_remove';
interface Gate {
  hold(name: Name, path: string): void;
  answer(let_through: boolean): void;
  call(name: Name, repo: string, path: string, bytes?: string): Promise<unknown>;
  waiting: boolean;
  writes: number;
}
type Gated = typeof window & {storeGate: Gate};

const gate = () => {
  interface Call { id: number; name: string; args?: {repo?: string; path?: string} }
  const post = Worker.prototype.postMessage;
  let core: Worker | null = null, id = -1, next: {name: string; path: string} | null = null, held: ((through: boolean) => void) | null = null;
  const g: Gate = {
    hold: (name, path) => { next = {name, path}; },
    answer: (through) => { const run = held; held = null; g.waiting = false; run?.(through); },
    call: (name, repo, path, bytes) => new Promise((done, fail) => {
      const worker = core!, mine = id--;
      const heard = ({data}: MessageEvent<{id: number; ok?: unknown; error?: string}>) => {
        if (data.id !== mine) return;
        worker.removeEventListener('message', heard);
        if (data.error !== undefined) fail(Error(data.error)); else done(data.ok);
      };
      worker.addEventListener('message', heard);
      Reflect.apply(post, worker, [{id: mine, name, args: {repo, path, bytes}}]);
    }),
    waiting: false, writes: 0,
  };
  (window as Gated).storeGate = g;
  Worker.prototype.postMessage = function (this: Worker, ...args: unknown[]) {
    const said = args[0] as Call | {batch: Call[]} | {init: {reader?: boolean}} | null, go = () => Reflect.apply(post, this, args);
    if (!said || typeof said !== 'object') { go(); return; }
    if ('init' in said) { if (!said.init.reader) core ??= this; go(); return; }
    const calls = 'batch' in said ? said.batch : [said];
    g.writes += calls.filter((c) => c.name === 'repo_write').length;
    const caught = next && calls.find((c) => c.name === next!.name && c.args?.path === next!.path);
    if (!caught) { go(); return; }
    next = null;
    g.waiting = true;
    held = (through) => {
      if (through) { go(); return; }
      const rest = calls.filter((c) => c !== caught);
      if (rest.length) Reflect.apply(post, this, [{batch: rest}]);
      queueMicrotask(() => this.dispatchEvent(new MessageEvent('message', {data: {id: caught.id, error: 'The disk is full'}})));
    };
  };
};

/** The app in `page`, its store behind the gate; its Prompt never starts. */
export async function gated(page: Page): Promise<App> {
  await page.route('**/webroot/**', (route) => route.abort());
  await page.addInitScript(gate);
  await page.goto(process.env.SELFTEST_APP!);
  const app = new App(page);
  await app.settled();
  return app;
}

export class StoreGate {
  private readonly page: Page;
  constructor(page: Page) { this.page = page; }
  hold(name: Name, path = 'README.md') { return this.page.evaluate(([name, path]) => (window as Gated).storeGate.hold(name, path), [name, path] as const); }
  /** The held call goes through, or is refused; waited for first. */
  async answer(through: boolean) {
    await this.page.waitForFunction(() => (window as Gated).storeGate.waiting);
    await this.page.evaluate((through) => (window as Gated).storeGate.answer(through), through);
  }
  waiting() { return this.page.waitForFunction(() => (window as Gated).storeGate.waiting); }
  writes() { return this.page.evaluate(() => (window as Gated).storeGate.writes); }
  call(name: Name, repo: string, path: string, text = '') {
    return this.page.evaluate(([name, repo, path, bytes]) => (window as Gated).storeGate.call(name, repo, path, bytes), [name, repo, path, Buffer.from(text).toString('base64')] as const);
  }
}

/** The same browser's other tab, which writes what the first is showing. */
export async function otherTab(context: BrowserContext, first: Page): Promise<StoreGate> {
  const page = await context.newPage();
  await gated(page);
  await first.bringToFront();
  return new StoreGate(page);
}
