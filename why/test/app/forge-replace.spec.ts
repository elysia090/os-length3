import type {Page} from '@playwright/test';
import {App} from './app.ts';
import {expect, test} from './fixtures.ts';

type Edit = 'repo_remove' | 'repo_put';
type Writer = (op: Edit, repo: string, path: string, text: string) => Promise<void>;
type WindowWithCore = typeof window & {forgeWrite: Writer; forgeWatch: (repo: string, path: string) => void};

/** Drive actual core operations in the writer's tab. In the observing tab the page and its Worker receive the
 * same broadcast independently. Make selected reads check the current disk generation first, so the test can
 * control the order Forge sees real deletions and replacements without depending on which receiver runs first. */
function coreDriver() {
  type Reply = {id: number; error?: string};
  type Request = {id: number; name: string; args?: {repo?: string; path?: string}};
  const post = Worker.prototype.postMessage;
  let core: Worker | undefined, id = -1;
  const watched = new Map<string, Set<string>>();
  const w = window as WindowWithCore;
  w.forgeWatch = (repo, path) => {
    const paths = watched.get(repo) ?? new Set<string>();
    paths.add(path);
    watched.set(repo, paths);
  };
  w.forgeWrite = (name, repo, path, text) => new Promise((resolve, reject) => {
    if (!core) throw Error('No store worker');
    const request = id--, worker = core;
    const reply = ({data}: MessageEvent<Reply>) => {
      if (data.id !== request) return;
      worker.removeEventListener('message', reply);
      if (data.error !== undefined) reject(Error(data.error));
      else resolve();
    };
    worker.addEventListener('message', reply);
    Reflect.apply(post, worker, [{id: request, name, args: {repo, path, bytes: btoa(text)}}]);
  });
  Worker.prototype.postMessage = function (this: Worker, ...args: unknown[]) {
    const call = args[0] as Request | {batch: Request[]} | {init: {reader?: boolean}} | undefined;
    if (call && typeof call === 'object') {
      if ('init' in call) {
        if (!call.init.reader) core = this;
      } else if (this === core && watched.size) {
        const requests = 'batch' in call ? call.batch : [call];
        const repos = new Set<string>();
        for (const request of requests) {
          const {repo, path} = request.args ?? {};
          if (request.name === 'repo_read' && repo && path && watched.get(repo)?.has(path)) repos.add(repo);
        }
        if (repos.size) {
          // This is a local read, but the Worker's batch still goes through the lock and reloads stale IndexedDB
          // state before running the batch. Do not inject or replay any change notice.
          const check = Array.from(repos, (repo) => ({id: id--, name: 'history_changed', args: {repo}}));
          Reflect.apply(post, this, [{batch: [...check, ...requests]}, ...args.slice(1)]);
          return;
        }
      }
    }
    Reflect.apply(post, this, args);
  };
}

async function open(page: Page) {
  await page.route('**/webroot/**', (route) => route.abort());
  await page.addInitScript(coreDriver);
  await page.goto(process.env.SELFTEST_APP!);
  const app = new App(page);
  await app.settled();
  return app;
}

async function changes(page: Page) {
  const other = await page.context().newPage();
  await open(other);
  await page.bringToFront();
  const edit = (op: Edit, repo: string, path: string, text = '') =>
    other.evaluate(({op, repo, path, text}) => (window as WindowWithCore).forgeWrite(op, repo, path, text), {op, repo, path, text});
  return {
    remove: async (repo: string, path: string) => {
      await page.evaluate(({repo, path}) => (window as WindowWithCore).forgeWatch(repo, path), {repo, path});
      await edit('repo_remove', repo, path);
      // Wait for this editor to report the missing file, not just for the other tab's write to finish.
      await expect(paper(page, repo, path).getByText('File could not be read in full.', {exact: true})).toHaveCount(1);
    },
    put: (repo: string, path: string, text: string) => edit('repo_put', repo, path, text),
  };
}

async function holdClock(page: Page) {
  await page.clock.install();
  await page.clock.pauseAt(Date.now() + 2000);
}

const paper = (page: Page, repo: string, path: string) =>
  page.locator(`section.desk[data-repo="${repo}"] .desk-box[data-key="${path}"]`);
const area = (page: Page, repo: string, path: string) => paper(page, repo, path).locator('textarea.code-edit');

test('two overlapping remove-and-replace saves keep both Forge editors and the caret', async ({page}) => {
  const app = await open(page);
  await app.newRepo.make('cedar');
  await app.file.named('cedar', '', 'New file', 'second.md');
  await app.forge.editFile('second.md', 'A second document.\n');
  await app.file.close();
  await app.rail.go('forge');
  const writer = await changes(page);
  const a = area(page, 'cedar', 'README.md'), b = area(page, 'cedar', 'second.md');
  const aText = await a.inputValue(), bText = await b.inputValue();
  const draft = aText + '\nAn unsaved draft.\n';
  const first = await a.elementHandle(), second = await b.elementHandle();
  await app.forge.takePaper('README.md');
  await holdClock(page);
  await writer.remove('cedar', 'README.md');
  // The editor has paused saving while it cannot read the file, but the local draft can still be worked on.
  await a.fill(draft);
  await a.evaluate((el: HTMLTextAreaElement) => { el.focus(); el.setSelectionRange(1, 4, 'backward'); });
  await expect(a).toBeFocused();
  await page.clock.runFor(200);
  await writer.remove('cedar', 'second.md');
  await writer.put('cedar', 'second.md', bText + 'Externally replaced.\n');
  await writer.put('cedar', 'README.md', aText + '\nExternally replaced.\n');
  expect(await first.evaluate(el => el.isConnected), 'a second pending removal must not close the first editor').toBe(true);
  await expect(b).toHaveValue(bText + 'Externally replaced.\n');
  await expect(app.forge.piece('README.md').getByRole('button', {name: 'Keep external'})).toBeVisible();
  await page.clock.runFor(801);
  expect(await first.evaluate(el => el.isConnected), 'the replaced editor must stay when its former timer expires').toBe(true);
  expect(await second.evaluate(el => el.isConnected), 'the second editor must not be remounted either').toBe(true);
  await expect(a).toHaveValue(draft);
  await expect(a).toBeFocused();
  expect(await a.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd, el.selectionDirection]))
    .toEqual([1, 4, 'backward']);
});

test('the same path on a different desk neither expires nor rescues a genuinely removed paper', async ({page}) => {
  const app = await open(page);
  await app.newRepo.make('cedar');
  await app.newRepo.openInForge();
  await app.newRepo.make('alder');
  await app.newRepo.openInForge();
  const writer = await changes(page);
  const missing = area(page, 'cedar', 'README.md'), active = area(page, 'alder', 'README.md');
  const activeEditor = await active.elementHandle();
  await active.focus();
  await holdClock(page);
  await writer.remove('cedar', 'README.md');
  await page.clock.runFor(200);
  await writer.remove('alder', 'README.md');
  await writer.put('alder', 'README.md', '# alder\n\nThis file came back.\n');
  await expect(active).toHaveValue('# alder\n\nThis file came back.\n');
  await page.clock.runFor(399);
  expect(await missing.count(), 'the other repo cannot end this path’s own grace period').toBe(1);
  await page.clock.runFor(1);
  await expect(missing).toHaveCount(0);
  await writer.put('cedar', 'unrelated.md', 'Another file, not the deleted paper.\n');
  await page.clock.runFor(601);
  await expect(missing).toHaveCount(0);
  expect(await activeEditor.evaluate(el => el.isConnected)).toBe(true);
  await expect(active).toBeFocused();
});

test('an explicit file or folder move still follows the path while another paper waits', async ({page}) => {
  const app = await open(page);
  await app.newRepo.make('cedar', {template: 'C'});
  await app.file.close();
  await app.rail.go('forge');
  const writer = await changes(page);
  const readme = area(page, 'cedar', 'README.md'), editor = await readme.elementHandle();
  const source = area(page, 'cedar', 'src/main.c'), original = await source.inputValue();
  const keys = () => app.forge.desk.locator('.desk-box').evaluateAll(boxes => boxes.map(box => (box as HTMLElement).dataset.key));
  const old = (await keys()).indexOf('src/main.c');
  expect(old).toBeGreaterThanOrEqual(0);

  await holdClock(page);
  await writer.remove('cedar', 'README.md');
  await app.forge.rename('src/main.c', 'changed.c');
  await expect(area(page, 'cedar', 'src/changed.c')).toHaveValue(original);
  await app.file.named('cedar', 'src', 'Rename', 'code');
  await expect(area(page, 'cedar', 'code/changed.c')).toHaveValue(original);
  expect((await keys()).indexOf('code/changed.c')).toBe(old);
  await expect(source).toHaveCount(0);
  await expect(area(page, 'cedar', 'src/changed.c')).toHaveCount(0);

  await writer.put('cedar', 'README.md', '# cedar\n\nSaved along the way.\n');
  await expect(readme).toHaveValue('# cedar\n\nSaved along the way.\n');
  await page.clock.runFor(601);
  expect(await editor.evaluate(el => el.isConnected)).toBe(true);
});
