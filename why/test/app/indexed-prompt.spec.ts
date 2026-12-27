import {publishedWorkerPath} from '../../../ricebox/distribution/format/worker-route.ts';
import {expect, test} from './fixtures.ts';
import {legacyHomeState, seedLegacyHome} from './fixtures/legacy-home.ts';
import {BROWSER_PROFILE} from './paths.ts';
import {App} from './app.ts';

if (BROWSER_PROFILE.kind !== 'indexed') throw new Error('Indexed Prompt needs the staged and pinned indexed root');

type AdmissionProbe = {
  prepared: boolean;
  release: (() => void) | null;
  releaseSeal: (() => void) | null;
  releaseClassification: (() => void) | null;
  sent: string[];
  heard: string[];
  seal: unknown[];
  mutate: (name: string, args: Record<string, unknown>) => Promise<{ok?: unknown; error?: string}>;
};
declare global {
  interface Window { indexedAdmissionProbe: AdmissionProbe }
}

/** Hold one real reply; the Worker, Core/WASI, IndexedDB and BroadcastChannel remain real. */
async function observeAdmission(page: App['page'], repo: string, hold: 'prepared' | 'seal') {
  await page.addInitScript(({path, hold, repo}) => {
    const BrowserWorker = window.Worker;
    let writer: Worker | undefined, sequence = 0;
    const probe: AdmissionProbe = {
      prepared: false, release: null, releaseSeal: null, releaseClassification: null,
      sent: [], heard: [], seal: [],
      // Use the real owning Core, without going through the page's observed store.
      // This makes the revision check, rather than the page change notification, decide the launch.
      mutate(name, args) {
        const core = writer;
        if (!core) throw new Error('The owning Core did not start');
        const id = --sequence;
        return new Promise(resolve => {
          const answer = (event: MessageEvent) => {
            if (event.data.id !== id) return;
            core.removeEventListener('message', answer);
            resolve(event.data);
          };
          core.addEventListener('message', answer);
          core.postMessage({id, name, args});
        });
      },
    };
    window.indexedAdmissionProbe = probe;
    window.Worker = class extends BrowserWorker {
      readonly guest: boolean;
      readonly revisionChecks = new Set<number>();
      readonly classifications = new Set<number>();
      constructor(url: string | URL, options?: WorkerOptions) {
        super(url, options);
        this.guest = new URL(url, location.href).pathname === path;
        this.addEventListener('message', event => {
          const data = event.data;
          if (this.revisionChecks.delete(data.id)) {
            probe.seal.push(data.ok);
            if (hold === 'seal') {
              event.stopImmediatePropagation();
              probe.releaseSeal = () => this.dispatchEvent(new MessageEvent('message', {data}));
              return;
            }
          }
          const replies: {id: number}[] = data.batch ?? [data];
          if (replies.some(reply => this.classifications.delete(reply.id)) && !probe.releaseClassification) {
            event.stopImmediatePropagation();
            probe.releaseClassification = () => this.dispatchEvent(new MessageEvent('message', {data}));
            return;
          }
          if (!this.guest || typeof data.type !== 'string') return;
          if (hold === 'prepared' && data.type === 'foreground-prepared' && !probe.prepared) {
            // Release the original challenge unchanged, after the committed edit.
            event.stopImmediatePropagation();
            probe.prepared = true;
            probe.release = () => this.dispatchEvent(new MessageEvent('message', {data}));
          } else {
            probe.heard.push(data.type);
          }
        });
      }
      override postMessage(message: unknown, options?: StructuredSerializeOptions | Transferable[]) {
        type Call = {id?: number; name?: string; args?: {repo?: string; path?: string}};
        const frame = message as Call & {init?: {reader?: boolean}; repoRevision?: unknown; type?: string; batch?: Call[]};
        if (frame.init && !frame.init.reader) writer = this;
        if (frame.repoRevision && frame.id !== undefined) this.revisionChecks.add(frame.id);
        if (hold === 'seal' && probe.releaseSeal && !probe.releaseClassification) {
          for (const call of frame.batch ?? [frame]) {
            if (call.id !== undefined && call.name === 'repo_read' &&
                call.args?.repo === repo && call.args.path === 'README.md') this.classifications.add(call.id);
          }
        }
        if (this.guest && frame.type) probe.sent.push(frame.type);
        if (Array.isArray(options)) super.postMessage(message, options);
        else super.postMessage(message, options);
      }
    };
  }, {path: '/' + publishedWorkerPath, hold, repo});
}

async function beginPrompt(app: App) {
  await app.forge.openPrompt();
  await app.forge.promptBox.press('Alt+1');
  await app.forge.promptBox.press(' ');
  await app.forge.promptBox.press('Backspace');
}

async function expectStaleStart(app: App, sealResult: boolean) {
  await expect(app.forge.prompt).toContainText('Failed to start');
  await expect(app.forge.prompt).toContainText('The local repository changed while the Prompt was starting');
  await expect.poll(() => app.page.evaluate(() => window.indexedAdmissionProbe.heard)).toContain('retiring');
  const trace = await app.page.evaluate(() => {
    const {sent, heard, seal} = window.indexedAdmissionProbe;
    return {sent, heard, seal};
  });
  expect(trace.seal).toEqual([sealResult]);
  expect(trace.sent).toEqual(['activate', 'retire']);
  expect(trace.heard).not.toContain('output');
  expect(trace.heard).not.toContain('tty');
}

test.describe('indexed WHY', () => {
  test('the common Worker starts Bash over the repo the browser kept', async ({app}) => {
    test.setTimeout(300_000);
    const workerURL = new URL('/' + publishedWorkerPath, app.page.url()).href;
    const workers = new Set<string>();
    app.page.on('worker', worker => { workers.add(worker.url()); });

    await app.newRepo.make('indexed-gate');
    await app.newRepo.openInForge();
    await app.forge.editFile('README.md', 'saved by the browser Core\n');
    await app.page.reload();
    await app.settled();
    await app.rail.go('forge');
    await expect(app.forge.editor('README.md')).toHaveValue('saved by the browser Core\n');
    await app.forge.startPrompt('indexed-gate');
    await expect.poll(() => workers.has(workerURL), {timeout: 15_000}).toBe(true);
    await app.forge.run('printf \'Bash=%s\\n%s\\n\' "$BASH_VERSION" "$(<README.md)"');
    const output = app.forge.prompt.locator('.term-out');
    await expect(output).toContainText(/^Bash=\d+\.\d+\.\d+\(\d+\)-release$/m, {timeout: 40_000});
    await expect(output).toContainText(/^saved by the browser Core$/m);
  });

  test('the migrated Home repo reaches indexed Bash in the same browser', async ({app}) => {
    test.setTimeout(300_000);
    const repo = 'indexed-legacy', kept = 'stored in the legacy volume';
    await test.step('leave the repo only in the legacy volume', async () => {
      await app.newRepo.make(repo);
      await app.newRepo.openInForge();
      await app.forge.editFile('README.md', kept + '\n');
      await seedLegacyHome(app.page);
      expect(await legacyHomeState(app.page)).toMatchObject({
        kept: ['root3-core'], before: expect.arrayContaining(['root3.os.repo']), repo: null,
      });
    });
    await test.step('migrate and reopen from Home in the same browser context', async () => {
      // Same origin and context, with no current volume: only the real migration can recover the file.
      await app.open();
      await expect.poll(() => legacyHomeState(app.page)).toEqual({kept: ['why-core'], before: [], repo});
      await app.forge.open(repo);
      await expect(app.forge.editor('README.md')).toHaveValue(kept + '\n');
    });
    await test.step('read the migrated text in real indexed Bash', async () => {
      const workerURL = new URL('/' + publishedWorkerPath, app.page.url()).href;
      const worker = app.page.waitForEvent('worker', {predicate: w => w.url() === workerURL, timeout: 240_000});
      await Promise.all([app.forge.startPrompt(repo), worker]);
      await app.forge.run(`printf 'Bash=%s\\n%s\\n' "$BASH_VERSION" "$(<README.md)"`);
      const output = app.forge.prompt.locator('.term-out');
      await expect(output).toContainText(/^Bash=\d+\.\d+\.\d+\(\d+\)-release$/m, {timeout: 40_000});
      await expect(output).toContainText(/^stored in the legacy volume$/m);
    });
    await test.step('exit the same shell and retain its real status', async () => {
      // The successful exit hides the input, so do not use run(), which waits on that input.
      await app.forge.promptBox.fill('exit 37');
      await app.forge.promptBox.press('Enter');
      await expect(app.forge.prompt.getByText('Exited with code 37', {exact: true})).toBeVisible();
      await expect(app.forge.promptBox).toBeHidden();
    });
  });
  test('the packaged Worker cannot admit a repo changed after preparation', async ({app}) => {
    test.setTimeout(300_000);
    const repo = 'indexed-stale';
    const before = 'old core revision\n', after = 'new core revision\n';
    await observeAdmission(app.page, repo, 'prepared');
    await app.page.reload();
    await app.settled();
    await app.newRepo.make(repo);
    await app.newRepo.openInForge();
    await app.forge.editFile('README.md', before);
    await beginPrompt(app);
    await expect.poll(() => app.page.evaluate(() => window.indexedAdmissionProbe.prepared), {timeout: 90_000}).toBe(true);

    const result = await app.page.evaluate(async ({repo, text}) => {
      const probe = window.indexedAdmissionProbe;
      const args = {repo, path: 'README.md'};
      const write = await probe.mutate('repo_write', {...args, text});
      if ('error' in write) return write;
      const read = await probe.mutate('repo_read', args);
      if ('error' in read) return read;
      probe.release?.();
      return read;
    }, {repo, text: after});
    expect(result).toMatchObject({ok: {text: after}});
    await expectStaleStart(app, false);
  });


  test('another tab can veto an answered seal before its edit is classified', async ({app}) => {
    test.setTimeout(300_000);
    const repo = 'indexed-elsewhere';
    await observeAdmission(app.page, repo, 'seal');
    await app.page.reload();
    await app.settled();
    await app.newRepo.make(repo);
    await app.newRepo.openInForge();
    await app.forge.editFile('README.md', 'old core revision\n');

    const other = new App(await app.page.context().newPage());
    try {
      await other.open();
      await other.forge.open(repo);
      await beginPrompt(app);
      await expect.poll(() => app.page.evaluate(() => window.indexedAdmissionProbe.seal), {timeout: 90_000}).toEqual([true]);
      await other.forge.editFile('README.md', 'new core revision\n');
      await expect.poll(() => app.page.evaluate(() => !!window.indexedAdmissionProbe.releaseClassification)).toBe(true);
      await app.page.evaluate(() => window.indexedAdmissionProbe.releaseSeal?.());
      await expectStaleStart(app, true);
    } finally {
      await app.page.evaluate(() => window.indexedAdmissionProbe.releaseClassification?.());
      await other.page.close();
    }
  });

});
