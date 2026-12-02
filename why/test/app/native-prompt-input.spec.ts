// The real Session and Tauri JS API in Chromium, with only the IPC boundary controlled.
// This verifies what the user sees on refusal; it is not a native desktop-window test.
import {expect, test} from '@playwright/test';
import {createServer, type ViteDevServer} from 'vite';
import {fileURLToPath} from 'node:url';
import type {Session} from '../../app/pages/bench/terminal.ts';
import type {InputRefusal} from '../../api/tauri.ts';

let server: ViteDevServer;
let origin: string;
test.beforeAll(async () => {
  server = await createServer({configFile: false, root: fileURLToPath(new URL('../../../', import.meta.url)),
    logLevel: 'silent', server: {host: '127.0.0.1', port: 0, hmr: false, watch: null},
    plugins: [{name: 'native-input-fixture', configureServer(s) {
      s.middlewares.use((req,res,next) => {
        if (req.url === '/native-input-fixture') res.writeHead(200, {'content-type': 'text/html'}).end('<!doctype html><title>Native input fixture</title>');
        else next();
      });
    }}]});
  await server.listen();
  const address = server.httpServer?.address();
  if (!address || typeof address === 'string') throw Error('No test address');
  origin = 'http://127.0.0.1:' + address.port;
});
test.afterAll(async () => { await server?.close(); });

declare global {
  interface Window { nativeFixture: {session: Session; reply?: InputRefusal; commands: string[]; inputs: string[]} }
}

test('a refusal is visible without killing a live Prompt or mistaking a partial command for a prompt', async ({page}) => {
  await page.goto(origin + '/native-input-fixture');
  await page.evaluate(async () => {
    const callbacks = new Map<number, (m: unknown) => void>();
    const commands: string[] = [], inputs: string[] = [];
    let serial = 0, listener = 0;
    const state: {reply?: InputRefusal} = {};
    const id = 7;
    const say = (text: string) => callbacks.get(listener)?.({event: 'prompt', id: listener, payload: {id, kind: 'output', text, code: 0}});
    const ipc = {
      transformCallback(fn: (m: unknown) => void) { callbacks.set(++serial, fn); return serial; },
      unregisterCallback(key: number) { callbacks.delete(key); },
      async invoke(name: string, args: {id?: number; text?: string; done?: {id: number}; handler?: number} = {}) {
        commands.push(name);
        if (name === 'plugin:event|listen') return listener = args.handler!;
        if (name === 'plugin:event|unlisten') return;
        if (name === 'root_native') return {native: true, why: null};
        if (name === 'root_status') return {current: {name: 'fixture'}};
        if (name === 'prompt_held') return null;
        if (name === 'prompt_open') {
          requestAnimationFrame(() => say('\x1b]133;D;0\x07\x1b]133;A\x07fixture> \x1b]133;B\x07'));
          return id;
        }
        if (name === 'prompt_input') {
          inputs.push(args.text!);
          const error = state.reply, done = callbacks.get(args.done!.id)!;
          state.reply = undefined;
          if (error?.kind === 'full') { done({index: 0, end: true}); throw error; }
          done({index: 0, message: error || null});
          done({index: 1, end: true});
          if (!error) requestAnimationFrame(() => say('done\n\x1b]133;D;0\x07\x1b]133;A\x07fixture> \x1b]133;B\x07'));
          return;
        }
        if (name === 'prompt_interrupt') return;
        if (name === 'prompt_close') return {before: {memory: 0, processes: 0}, left: 0, ms: 0};
        throw Error('Unexpected fixture command: ' + name);
      },
    };
    Object.defineProperty(window, '__TAURI_INTERNALS__', {value: ipc});
    Object.defineProperty(window, '__TAURI_EVENT_PLUGIN_INTERNALS__', {value: {unregisterListener: () => callbacks.delete(listener)}});
    const path = '/why/app/pages/bench/terminal.ts';
    const {Session} = await import(path) as typeof import('../../app/pages/bench/terminal.ts');
    const session = new Session('fixture');
    window.nativeFixture = {session, commands, inputs, get reply() { return state.reply; }, set reply(r) { state.reply = r; }};
    document.body.append(session.element);
    session.begin();
  });
  await expect.poll(() => page.evaluate(() => window.nativeFixture.session.promptLine)).toBe('fixture> ');

  const first = await page.evaluate(async () => {
    const f = window.nativeFixture;
    f.reply = {kind: 'full', message: 'Input is still waiting', written: 0};
    return f.session.run('one');
  });
  expect(first.status).toBeNull();
  await expect(page.getByText('Input is still waiting', {exact: true})).toBeVisible();
  expect(await page.evaluate(() => {
    const s = window.nativeFixture.session;
    return [s.running, s.ended, s.promptLine, s.commandPending];
  })).toEqual([true, false, 'fixture> ', false]);

  expect((await page.evaluate(() => window.nativeFixture.session.run('two'))).status).toBe(0);
  await expect(page.getByText('Input is still waiting', {exact: true})).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.nativeFixture.session.promptLine)).toBe('fixture> ');

  const provisional = await page.evaluate(() => {
    const f = window.nativeFixture;
    f.reply = {kind: 'write', message: 'Cannot send input: Broken pipe', written: 2};
    return f.session.run('three');
  });
  expect(provisional.status).toBeNull();
  await expect(page.getByText('Cannot send input: Broken pipe (some input was already sent)', {exact: true})).toBeVisible();
  expect(await page.evaluate(() => [window.nativeFixture.session.running,
    window.nativeFixture.session.commandPending, window.nativeFixture.session.promptLine])).toEqual([true, true, '']);

  const calls = await page.evaluate(async () => {
    const f = window.nativeFixture;
    f.session.interrupt();
    await f.session.stop();
    return {commands: f.commands, inputs: f.inputs, ended: f.session.ended};
  });
  expect(calls).toMatchObject({commands: expect.arrayContaining(['prompt_interrupt', 'prompt_close']),
    inputs: ['one\n', 'two\n', 'three\n'], ended: true});
});
