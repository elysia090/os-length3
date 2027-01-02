import {expect, test} from './fixtures.ts';

// Forge's index: a repo's files. One is made on the last line, renamed and deleted on its own, carried to a folder.

test.use({storageState: async ({helloC}, use) => { await use(helloC); }});
test.beforeEach(async ({app}) => { await app.newRepo.openInForge(); });

test('a file is made with the folders on its way, and the index marks the one in hand', async ({app}) => {
  await app.forge.write('docs/summer/packing.md', '- tent\n');
  await expect(app.forge.file('docs/summer/packing.md')).toHaveAttribute('aria-current', 'true');
  await app.forge.show('README.md');
  await expect(app.forge.file('README.md')).toHaveAttribute('aria-current', 'true');
  await expect(app.forge.file('docs/summer/packing.md')).toHaveAttribute('aria-current', 'false');
  // What is open stands as strokes at the index's foot, each the way back to its file.
  await app.forge.strokes.filter({hasText: 'packing.md'}).or(app.main.getByRole('group', {name: 'Open files'}).getByRole('button', {name: /packing\.md/})).first().click();
  await expect(app.forge.editor('docs/summer/packing.md')).toHaveValue('- tent\n');
});

test('a name that is taken, or no path, is refused where it is written', async ({app}) => {
  const last = app.forge.index.locator('.index-next');
  await last.locator('.index-row').click();
  const field = app.forge.index.locator('.name-in');
  await field.fill('README.md');
  await field.press('Enter');
  await expect(app.forge.line('README.md')).toContainText('Taken');
  await field.fill('.git/x');
  await field.press('Enter');
  await expect(app.forge.index.getByRole('alert').filter({visible: true})).toContainText('cannot start with "."');
  await expect(field).toBeFocused();
  await field.press('Escape');
  await expect(field).toHaveCount(0);
});

test('a file follows its new name, and a path moves it; the paper it is on goes with it', async ({app}) => {
  await app.forge.write('packing.md', '- tent\n');
  await app.file.rename('hello', 'packing.md', 'list.md');
  await expect(app.forge.file('list.md')).toBeFocused();
  await expect(app.forge.editor('list.md')).toHaveValue('- tent\n');
  await app.file.rename('hello', 'list.md', 'notes/list.md');
  await expect(app.forge.file('notes/list.md')).toBeVisible();
  await expect(app.forge.editor('notes/list.md')).toHaveValue('- tent\n');
  await app.file.rename('hello', 'notes', 'kept');
  await expect(app.forge.editor('kept/list.md')).toHaveValue('- tent\n');
});

test('a file is carried onto a folder, and onto the repo’s name back to its top, never into itself', async ({app}) => {
  await app.forge.write('notes/summer/packing.md', '- tent\n');
  await app.forge.line('notes/summer/packing.md').dragTo(app.forge.repoName);
  await expect(app.forge.file('packing.md')).toBeVisible();
  await app.forge.line('packing.md').dragTo(app.forge.line('notes'));
  await expect(app.forge.file('notes/packing.md')).toBeVisible();
  await app.forge.line('notes').dragTo(app.forge.line('notes/summer'));
  await expect(app.forge.file('notes/summer')).toBeVisible();
});

test('a line that says the same stays under the hand when files come and go around it', async ({app}) => {
  const line = await app.forge.line('README.md').elementHandle();
  await app.forge.write('notes/packing.md', '- tent\n');
  await app.file.rename('hello', 'notes/packing.md', 'aside.md');
  await expect(app.forge.file('notes/aside.md')).toBeVisible();
  expect(await line!.evaluate((el) => el.isConnected)).toBe(true);
  expect(await app.forge.index.locator('.index-line[data-path]').evaluateAll((all) => all.map((l) => (l as HTMLElement).dataset.path)))
    .toEqual(['docs', 'notes', 'notes/aside.md', 'src', 'src/main.c', 'Makefile', 'README.md']);
});

test('a file dropped from outside goes beside the one in hand, never over one already there', async ({app}) => {
  await app.forge.show('src/main.c');
  const drop = () => app.forge.paper.evaluate((el) => {
    const dt = new DataTransfer();
    dt.items.add(new File(['dropped\n'], 'notes.txt', {type: 'text/plain'}));
    for (const type of ['dragenter', 'dragover', 'drop']) el.dispatchEvent(new DragEvent(type, {bubbles: true, cancelable: true, dataTransfer: dt}));
  });
  await drop();
  await expect(app.forge.editor('src/notes.txt')).toHaveValue('dropped\n');
  await drop();
  await expect(app.forge.editor('src/notes (2).txt')).toHaveValue('dropped\n');
  await expect(app.forge.file('src/notes.txt')).toBeVisible();
});

test('a file deleted goes at once, and comes back where its line stood with what was in it', async ({app}) => {
  await app.forge.editFile('README.md', '# mine\n');
  await app.file.remove('hello', 'README.md');
  await expect(app.forge.file('README.md')).toHaveCount(0);
  await app.page.keyboard.press('Control+z');
  await expect(app.forge.editor('README.md')).toHaveValue('# mine\n');

  // A folder with all in it.
  await app.file.remove('hello', 'src');
  await app.forge.index.getByRole('button', {name: 'Undo'}).click();
  await expect(app.forge.file('src')).toBeVisible();
  await app.forge.show('src/main.c');
});

test('the index is gone along by the arrows, a folder opened and shut by them', async ({app}) => {
  await app.forge.file('src').focus();
  await app.page.keyboard.press('ArrowRight');
  await expect(app.forge.file('src')).toHaveAttribute('aria-expanded', 'true');
  await app.page.keyboard.press('ArrowDown');
  await expect(app.forge.file('src/main.c')).toBeFocused();
  await app.page.keyboard.press('ArrowLeft');
  await expect(app.forge.file('src')).toBeFocused();
  await app.page.keyboard.press('ArrowLeft');
  await expect(app.forge.file('src')).toHaveAttribute('aria-expanded', 'false');
});
