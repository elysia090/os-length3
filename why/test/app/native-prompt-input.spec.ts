// The real Session and Tauri JS API in Chromium, with only the IPC boundary controlled.
// This verifies what the user sees on refusal; it is not a native desktop-window test.
import {expect, test} from '@playwright/test';
import {createServer, type ViteDevServer} from 'vite';
import {spawnSync} from 'node:child_process';
import {randomUUID} from 'node:crypto';
import {fileURLToPath} from 'node:url';
import type {Session} from '../../app/pages/prompt/session.ts';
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
  current(): Session;
  holds(): string | null;
  holdReply: boolean;
  autoExit: boolean;
  left: number;
  responded: boolean;
  releaseOpen?: () => void;
  releaseClose?: () => void;
  stop?: Promise<string>;
  outcome?: string;
  answer?: Awaited<ReturnType<Session['run']>>;
  emit(kind: 'output' | 'exit', text: string, code?: number, why?: string, owner?: number): void;
  report(): {ended: boolean; running: boolean; gone: number; unregistered: boolean; text: string};
}

declare global { interface Window {
  nativeFixture: Fixture;
  runFixedTestCommand?: (line: string) => Promise<{stdout: string; code: number}>;
} }

async function launch(page: import('@playwright/test').Page, holdOpen = false, firstPrompt: 'automatic' | 'manual' | 'bare' = 'automatic') {
  await page.goto(origin + '/native-input-fixture');
  await page.evaluate(async ({holdOpen, firstPrompt}) => {
    const callbacks = new Map<number, (m: unknown) => void>();
    const commands: string[] = [], inputs: string[] = [];
    let serial = 0, listener = 0, gone = 0, unregistered = false;
    let id = 0;
    const emit: Fixture['emit'] = (kind, text, code = 0, why, owner = id) => {
      callbacks.get(listener)?.({event: 'prompt', id: listener, payload: {id: owner, kind, text, code, why}});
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
        if (name === 'root_status') return {current: {name: 'fixture', distro: firstPrompt === 'bare' ? 'debian' : null}};
        if (name === 'prompt_held') return null;
        if (name === 'prompt_open') {
          id++;
          if (holdOpen && id === 1) {
            say('first owner before handoff\n');
            say(first);
            await new Promise<void>(resolve => { f.releaseOpen = resolve; });
          } else if (firstPrompt === 'automatic') requestAnimationFrame(() => say(first));
          return id;
        }
        if (name === 'prompt_input') {
          inputs.push(args.text!);
          const error = f.reply, done = callbacks.get(args.done!.id)!;
          f.reply = undefined;
          if (error?.kind === 'full') { done({index: 0, end: true}); throw error; }
          done({index: 0, message: error || null});
          done({index: 1, end: true});
          if (!error && window.runFixedTestCommand) {
            const {stdout, code} = await window.runFixedTestCommand(args.text!);
            say(stdout);
            emit('exit', '', code);
          } else if (!error && firstPrompt === 'automatic') requestAnimationFrame(() => say('done\n'+first));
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
    const path = '/why/app/pages/prompt/session.ts';
    const {sessionFor} = await import(path) as typeof import('../../app/pages/prompt/session.ts');
    const owners = '/why/app/pages/prompt/sessions.ts', runtime = '/why/app/pages/runtime/running.ts';
    const {promptHolds} = await import(owners) as typeof import('../../app/pages/prompt/sessions.ts');
    const {running} = await import(runtime) as typeof import('../../app/pages/runtime/running.ts');
    const current = () => sessionFor('fixture'), session = current();
    const f: Fixture = {session, current, holds: () => promptHolds('fixture'), commands, inputs, holdReply: false, autoExit: true, left: 0, responded: false, emit,
      report: () => ({ended: session.ended, running: session.running, gone, unregistered, text: session.element.textContent ?? ''})};
    window.nativeFixture = f;
    session.element.addEventListener('term-gone', () => gone++);
    document.body.append(session.element, running({openPrompt() {}} as unknown as import('../../app/pages/kit/context.ts').Context));
    session.begin();
  }, {holdOpen, firstPrompt});
  if (holdOpen) await expect.poll(() => page.evaluate(() => !!window.nativeFixture.releaseOpen)).toBe(true);
  else if (firstPrompt === 'automatic') await expect.poll(() => page.evaluate(() => window.nativeFixture.session.promptLine)).toBe('fixture> ');
  else await expect.poll(() => page.evaluate(() => window.nativeFixture.session.running)).toBe(true);
}

for (const framed of [false, true]) test(`${framed ? 'framed' : 'legacy'}: startup output is not an Agent command result`, async ({page}) => {
  await page.clock.install();
  await launch(page, false, 'manual');
  const nonce = randomUUID(), command = `printf 'actual:%s\\n' '${nonce}'; false`;
  const snapshot = () => page.evaluate(() => {
    const {inputs, answer} = window.nativeFixture;
    return {inputs, answer: answer ?? null};
  });
  await page.evaluate(command => {
    const f = window.nativeFixture;
    f.emit('output', 'preparing environment\n');
    void f.session.run(command).then(answer => { f.answer = answer; });
  }, command);
  await page.clock.fastForward(3500);
  await page.evaluate(() => {
    const f = window.nativeFixture;
    f.emit('output', 'preparation finished\n\x1b]133;D;0\x07');
  });
  expect(await snapshot()).toEqual({inputs: [], answer: null});

  await page.evaluate(framed => {
    window.nativeFixture.emit('output', framed ? '\x1b]133;A\x07fixture> \x1b]133;B\x07' : 'fixture $ ');
  }, framed);
  await expect.poll(snapshot).toEqual({inputs: [command+'\n'], answer: null});
  const {inputs} = await snapshot();
  const bash = spawnSync('bash', ['--noprofile', '--norc'], {input: inputs[0], encoding: 'utf8'});
  expect([bash.stdout, bash.status]).toEqual([`actual:${nonce}\n`, 1]);
  await page.evaluate(({stdout, code}) => {
    window.nativeFixture.emit('output', stdout + '\x1b]133;D;' + code + '\x07');
  }, {stdout: bash.stdout, code: bash.status});
  expect((await snapshot()).answer).toEqual({output: bash.stdout, status: 1});
});

test('a native distro with no shell signals can still run an Agent command', async ({page}) => {
  await launch(page, false, 'bare');
  await page.evaluate(() => {
    const f = window.nativeFixture;
    void f.session.run('fixture command').then(answer => { f.answer = answer; });
    f.emit('output', 'fixture $ ');
  });
  await expect.poll(() => page.evaluate(() => window.nativeFixture.inputs)).toEqual(['fixture command\n']);
  await page.evaluate(() => window.nativeFixture.emit('exit', '', 0));
  expect(await page.evaluate(() => window.nativeFixture.answer?.status)).toBeNull();
});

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

test('Runtime offers Stop while a native launch is awaiting its handle', async ({page}) => {
  await launch(page, true);
  const row = page.getByRole('listitem').filter({hasText: 'fixture'});
  await expect(row).toContainText('Starting…');
  await row.getByRole('button', {name:'Stop'}).click();
  await page.evaluate(() => window.nativeFixture.releaseOpen?.());
  await expect.poll(() => page.evaluate(() => window.nativeFixture.report().ended)).toBe(true);
  expect(await page.evaluate(() => window.nativeFixture.holds())).toBeNull();
});

test('Stop fences input during open and preserves Busy until actual retirement; restart has a fresh owner', async ({page}) => {
  await launch(page, true);
  await page.evaluate(() => {
    const f = window.nativeFixture;
    f.autoExit = false;
    f.session.send('not for the next shell');
  });
  await stopped(page);
  expect(await page.evaluate(() => window.nativeFixture.session.send('too late'))).toBe(false);
  await page.evaluate(() => window.nativeFixture.releaseOpen?.());
  await expect.poll(() => page.evaluate(() => window.nativeFixture.responded)).toBe(true);
  expect(await page.evaluate(() => {
    const f = window.nativeFixture;
    return [f.holds(), f.report().ended, f.inputs, f.report().text.includes('first owner before handoff')];
  })).toEqual(['busy', false, [], false]);
  await page.evaluate(() => window.nativeFixture.emit('exit', '', 0));
  expect(await page.evaluate(() => window.nativeFixture.stop)).toBe('ok');
  expect(await page.evaluate(() => window.nativeFixture.holds())).toBeNull();

  await page.getByRole('button', {name:'Restart'}).click();
  await expect.poll(() => page.evaluate(() => window.nativeFixture.current().promptLine)).toBe('fixture> ');
  const nonce = randomUUID(), command = `printf 'fresh:%s\\n' '${nonce}'; exit 37`;
  // Pass only the fixed command actually sent by this renderer to Bash. No network shell endpoint:
  // the test's private binding refuses other input and reports Bash's stdout and exit over the controlled IPC.
  await page.exposeFunction('runFixedTestCommand', (line: string) => {
    expect(line).toBe(command + '\n');
    const bash = spawnSync('bash', ['--noprofile', '--norc'], {input:line, encoding:'utf8'});
    expect([bash.stdout,bash.status]).toEqual([`fresh:${nonce}\n`,37]);
    return {stdout:bash.stdout, code:bash.status!};
  });
  expect(await page.evaluate(command => {
    const f = window.nativeFixture;
    f.emit('output', 'stale predecessor output\n', 0, undefined, 1);
    f.emit('exit', '', 99, undefined, 1);
    return f.current() !== f.session && f.current().send(command);
  }, command)).toBe(true);
  await expect.poll(() => page.evaluate(() => window.nativeFixture.inputs)).toEqual([command + '\n']);
  await expect.poll(() => page.evaluate(() => window.nativeFixture.current().element.textContent)).toContain(`fresh:${nonce}`);
  expect(await page.evaluate(() => window.nativeFixture.current().element.textContent)).not.toContain('stale predecessor output');
  expect(await page.evaluate(() => {
    const f=window.nativeFixture;
    return [f.current().element.textContent?.includes('Exited with code 37'), f.current().ended, f.holds(),
      f.commands.filter(c=>c==='prompt_open').length, f.commands.filter(c=>c==='prompt_close').length];
  })).toEqual([true,true,null,2,1]);
});

test('a refused startup Stop stays visible and does not release old queued input on the next prompt', async ({page}) => {
  await launch(page, true);
  const row = page.getByRole('listitem').filter({hasText: 'fixture'});
  await page.evaluate(() => {
    const f = window.nativeFixture;
    f.autoExit = false;
    f.left = 1;
    f.session.send('queued before Stop');
    void f.session.run('queued run before Stop');
  });
  await row.getByRole('button', {name:'Stop'}).click();
  await page.evaluate(() => window.nativeFixture.releaseOpen?.());
  await expect(row.getByRole('alert').filter({hasText:'The Prompt has processes remaining'})).toBeVisible();
  expect(await page.evaluate(() => window.nativeFixture.holds())).toBe('busy');
  expect(await page.evaluate(() => window.nativeFixture.session.send('after refusal, before prompt'))).toBe(false);
  await page.evaluate(async () => {
    const f = window.nativeFixture;
    f.emit('output', '\x1b]133;A\x07fixture> \x1b]133;B\x07');
    await new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
  });
  expect(await page.evaluate(() => {
    const f = window.nativeFixture;
    f.session.typeIn('raw after refusal');
    f.session.endOfInput();
    return f.session.send('after refusal, after prompt');
  })).toBe(false);
  expect(await page.evaluate(() => window.nativeFixture.inputs)).toEqual([]);

  await page.evaluate(() => {
    const f = window.nativeFixture;
    f.left = 0;
    f.autoExit = true;
  });
  await row.getByRole('button', {name:'Stop'}).click();
  await expect.poll(() => page.evaluate(() => window.nativeFixture.report().ended)).toBe(true);
  expect(await page.evaluate(() => window.nativeFixture.holds())).toBeNull();
});
