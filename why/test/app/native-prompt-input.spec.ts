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


interface Fixture {
  session: Session;
  reply?: InputRefusal;
  commands: string[];
  inputs: string[];
  holdReply: boolean;
  autoExit: boolean;
  left: number;
  responded: boolean;
  releaseOpen?: () => void;
  releaseClose?: () => void;
  stop?: Promise<string>;
  outcome?: string;
  emit(kind: 'output' | 'exit', text: string, code?: number, why?: string): void;
  report(): {ended: boolean; running: boolean; gone: number; unregistered: boolean; text: string};
}

declare global { interface Window { nativeFixture: Fixture } }

async function launch(page: import('@playwright/test').Page, holdOpen = false) {
  await page.goto(origin + '/native-input-fixture');
  await page.evaluate(async (holdOpen) => {
    const callbacks = new Map<number, (m: unknown) => void>();
    const commands: string[] = [], inputs: string[] = [];
    let serial = 0, listener = 0, gone = 0, unregistered = false;
    const id = 7;
    const emit: Fixture['emit'] = (kind, text, code = 0, why) => {
      callbacks.get(listener)?.({event: 'prompt', id: listener, payload: {id, kind, text, code, why}});
    };
    const say = (text: string) => emit('output', text);
    const first = '\x1b]133;D;0\x07\x1b]133;A\x07fixture> \x1b]133;B\x07';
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
          if (holdOpen) {
            say(first);
            await new Promise<void>(resolve => { f.releaseOpen = resolve; });
          } else requestAnimationFrame(() => say(first));
          return id;
        }
        if (name === 'prompt_input') {
          inputs.push(args.text!);
          const error = f.reply, done = callbacks.get(args.done!.id)!;
          f.reply = undefined;
          if (error?.kind === 'full') { done({index: 0, end: true}); throw error; }
          done({index: 0, message: error || null});
          done({index: 1, end: true});
          if (!error) requestAnimationFrame(() => say('done\n'+first));
          return;
        }
        if (name === 'prompt_interrupt') return;
        if (name === 'prompt_close') {
          if (f.holdReply) await new Promise<void>(resolve => { f.releaseClose = resolve; });
          f.responded = true;
          if (f.autoExit && !f.left) requestAnimationFrame(() => emit('exit', '', -1));
          return {before: {memory: 0, processes: f.left}, left: f.left, ms: f.left ? null : 0};
        }
        throw Error('Unexpected fixture command: ' + name);
      },
    };
    Object.defineProperty(window, '__TAURI_INTERNALS__', {value: ipc});
    Object.defineProperty(window, '__TAURI_EVENT_PLUGIN_INTERNALS__', {value: {unregisterListener() {
      unregistered = true;
      callbacks.delete(listener);
    }}});
    const path = '/why/app/pages/bench/terminal.ts';
    const {Session} = await import(path) as typeof import('../../app/pages/bench/terminal.ts');
    const session = new Session('fixture');
    const f: Fixture = {session, commands, inputs, holdReply: false, autoExit: true, left: 0, responded: false, emit,
      report: () => ({ended: session.ended, running: session.running, gone, unregistered, text: session.element.textContent ?? ''})};
    window.nativeFixture = f;
    session.element.addEventListener('term-gone', () => gone++);
    document.body.append(session.element);
    session.begin();
  }, holdOpen);
  if (holdOpen) await expect.poll(() => page.evaluate(() => !!window.nativeFixture.releaseOpen)).toBe(true);
  else await expect.poll(() => page.evaluate(() => window.nativeFixture.session.promptLine)).toBe('fixture> ');
}

test('a refusal is visible without killing a live Prompt or mistaking a partial command for a prompt', async ({page}) => {
  await launch(page);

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

async function stopped(page: import('@playwright/test').Page) {
  await page.evaluate(() => {
    const f = window.nativeFixture;
    f.stop = f.session.stop().then(() => f.outcome = 'ok', e => f.outcome = String(e));
  });
}

for (const eventFirst of [false, true]) test((eventFirst ? 'exit before reply' : 'reply before exit') +
  ': native Stop keeps output and finalizes the same Prompt once', async ({page}) => {
  await launch(page);
  await page.evaluate(eventFirst => {
    const f = window.nativeFixture;
    f.autoExit = false; f.holdReply = eventFirst;
  }, eventFirst);
  await stopped(page);
  await expect.poll(() => page.evaluate(eventFirst => {
    const f = window.nativeFixture;
    return eventFirst ? !!f.releaseClose : f.responded;
  }, eventFirst)).toBe(true);
  expect(await page.evaluate(() => window.nativeFixture.report())).toMatchObject({ended: false, running: true, gone: 0, unregistered: false});
  await page.evaluate(() => {
    const f = window.nativeFixture;
    f.emit('output', 'retained tail\n');
    f.emit('exit', '', -1);
    // A late notification must not redefine the boundary even if the listener is still there.
    f.emit('output', 'not part of this Prompt\n');
    f.emit('exit', '', 83);
  });
  if (eventFirst) {
    expect(await page.evaluate(() => window.nativeFixture.report())).toMatchObject({ended: false, running: true, gone: 0, unregistered: false});
    await page.evaluate(() => window.nativeFixture.releaseClose?.());
  }
  expect(await page.evaluate(() => window.nativeFixture.stop)).toBe('ok');
  await expect.poll(() => page.evaluate(() => window.nativeFixture.report().text)).toContain('retained tail');
  const report = await page.evaluate(() => window.nativeFixture.report());
  expect(report).toMatchObject({ended: true, running: false, gone: 1, unregistered: true});
  expect(report.text).not.toContain('not part of this Prompt');
});

for (const holdOpen of [false, true]) test((holdOpen ? 'Stop during open' : 'Stop on a live Prompt') +
  ': timeout retains output until one actual native exit', async ({page}) => {
  await launch(page, holdOpen);
  await page.evaluate(() => { const f=window.nativeFixture; f.autoExit=false; f.left=1; });
  await stopped(page);
  if (holdOpen) {
    expect(await page.evaluate(() => window.nativeFixture.report())).toMatchObject({ended: false, gone: 0, unregistered: false});
    await page.evaluate(() => window.nativeFixture.releaseOpen?.());
  }
  expect(await page.evaluate(() => window.nativeFixture.stop)).toContain('The Prompt has processes remaining');
  expect(await page.evaluate(() => window.nativeFixture.report())).toMatchObject({ended: false, running: true, gone: 0, unregistered: false});
  await page.evaluate(() => {
    const f = window.nativeFixture;
    f.emit('output', 'tail after timeout\n');
    f.emit('exit', '', 31, 'Some Prompt output could not be read: fixture');
  });
  await expect.poll(() => page.evaluate(() => window.nativeFixture.report().text)).toContain('tail after timeout');
  const report = await page.evaluate(() => window.nativeFixture.report());
  expect(report).toMatchObject({ended: true, running: false, gone: 1, unregistered: true});
  expect(report.text).toContain('Exited with code 31');
  expect(report.text).toContain('Some Prompt output could not be read: fixture');
});
