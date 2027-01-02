import {expect, test} from '@playwright/test';
import {gated, otherTab, StoreGate} from './support/store-gate.ts';

// What is written in Forge is never lost: not by a save refused, not by another tab writing the same file, not by a name
// changed meanwhile. The store is held or refused at its door (support/store-gate.ts).

test('a file shown twice is one file: what is written in either is in both, and saved once', async ({page}) => {
  const app = await gated(page), store = new StoreGate(page);
  await app.newRepo.make('pine');
  const left = app.forge.editor('README.md'), right = page.getByRole('textbox', {name: 'Edit README.md beside', exact: true});
  await left.press('Shift+F10');
  await app.file.line('Beside').click();
  await expect(right).toBeFocused();
  const before = await store.writes();
  await right.press('Control+End');
  await page.keyboard.insertText('Written beside.');
  await expect(left).toHaveValue('# pine\nWritten beside.');
  await right.press('Control+s');
  await expect.poll(() => store.writes()).toBe(before + 1);
  await left.press('Shift+F10');
  await app.file.line('Close beside').click();
  await expect(right).toHaveCount(0);

  // Another name for the repo: the papers stay, and what is written next goes there.
  await app.rail.go('home');
  await app.home.of(app.home.repo('pine'));
  await app.home.line('Rename').click();
  await app.main.locator('.name-in').fill('cedar');
  await page.keyboard.press('Enter');
  await app.rail.go('forge');
  await expect(app.forge.repoName).toHaveText('cedar');
  await expect(left).toHaveValue('# pine\nWritten beside.');
  await app.forge.editFile('README.md', '# cedar\n');
  expect(await store.call('repo_read', 'cedar', 'README.md')).toMatchObject({text: '# cedar\n'});
});

test('a save refused is said where it is written, with all of it still there, and tried again', async ({page}) => {
  const app = await gated(page), store = new StoreGate(page);
  await app.newRepo.make('pine');
  await store.hold('repo_write');
  await app.forge.editor('README.md').fill('Kept, whatever the disk says.');
  await app.forge.editor('README.md').press('Control+s');
  await store.answer(false);
  await expect(app.forge.fileState('README.md')).toContainText('The disk is full');
  await expect(app.forge.editor('README.md')).toHaveValue('Kept, whatever the disk says.');
  await app.forge.fileState('README.md').getByRole('button', {name: 'Try again'}).click();
  await expect(app.forge.fileState('README.md')).toBeHidden();
  expect(await store.call('repo_read', 'pine', 'README.md')).toMatchObject({text: 'Kept, whatever the disk says.'});
});

test('a file is renamed only once what was written in it is saved; refused, nothing moves and its new name waits', async ({page}) => {
  const app = await gated(page), store = new StoreGate(page);
  await app.newRepo.make('pine');
  await store.hold('repo_write');
  await app.forge.editor('README.md').fill('Goes along with its name.');
  await app.file.of(app.forge.line('README.md'));
  await app.file.line('Rename').click();
  const field = app.forge.index.locator('.name-in');
  await field.fill('work.md');
  await field.press('Enter');
  await store.answer(false);
  await expect(app.forge.index).toContainText('Could not save README.md. Nothing was moved.');
  await expect(field).toHaveText('work.md');
  await expect(field).toBeFocused();
  await field.press('Enter');
  await expect(app.forge.editor('work.md')).toHaveValue('Goes along with its name.');
  expect(await store.call('repo_read', 'pine', 'work.md')).toMatchObject({text: 'Goes along with its name.'});
});

test('a file another tab makes unreadable here is not written over: what was being written can be kept as a copy', async ({page, context}) => {
  const app = await gated(page), store = new StoreGate(page), other = await otherTab(context, page);
  await app.newRepo.make('pine');
  await expect(app.forge.editor('README.md')).toHaveValue('# pine\n');
  const before = await store.writes();
  await store.hold('repo_read');
  await other.call('repo_put', 'pine', 'README.md', '\0\u0001\0');
  await store.waiting();
  await app.forge.editor('README.md').fill('Keep this as another file.');
  await app.forge.editor('README.md').press('Control+s');
  expect(await store.writes(), 'nothing is saved over what has not been read').toBe(before);
  await store.answer(true);
  const ask = app.main.getByRole('group', {name: 'Recover unsaved changes'});
  await ask.getByRole('button', {name: 'Keep a copy'}).click();
  await expect(ask).toContainText('Draft kept as README.md.draft.');
  expect(await other.call('repo_read', 'pine', 'README.md.draft')).toMatchObject({text: 'Keep this as another file.'});
  await ask.getByRole('button', {name: 'Reload original'}).click();
  await expect(app.main.getByText('Binary, 3 B')).toBeVisible();
});

test('too large to be saved as it is written, a file is saved whole when asked, and what is written meanwhile too', async ({page}) => {
  const app = await gated(page), store = new StoreGate(page);
  await app.newRepo.make('pine');
  const editor = app.forge.editor('README.md');
  await editor.evaluate((area: HTMLTextAreaElement) => {
    area.value = `${'a'.repeat(1024)}\n`.repeat(260);
    area.setSelectionRange(0, 0);
    area.dispatchEvent(new InputEvent('input', {bubbles: true, inputType: 'insertFromPaste'}));
  });
  await editor.press('Control+s');
  await store.hold('repo_put');
  await app.main.getByRole('button', {name: 'Save it whole'}).click();
  await store.waiting();
  await editor.fill('Short again.');
  await store.answer(true);
  await expect.poll(async () => (await store.call('repo_read', 'pine', 'README.md') as {text: string}).text).toBe('Short again.');
  await expect(editor).toHaveValue('Short again.');
  await expect(app.main.getByRole('group', {name: 'Recover unsaved changes'})).toHaveCount(0);
});

test('a program that saves by taking a file away and making it anew leaves its paper, the words and the caret', async ({page, context}) => {
  const app = await gated(page), other = await otherTab(context, page);
  await app.newRepo.make('pine');
  await app.forge.write('second.md', 'second\n');
  await app.forge.show('README.md');
  const editor = app.forge.editor('README.md'), same = await editor.elementHandle();
  await editor.click();
  await editor.evaluate((e: HTMLTextAreaElement) => e.setSelectionRange(1, 4, 'backward'));
  for (const path of ['README.md', 'second.md']) await other.call('repo_remove', 'pine', path);
  await other.call('repo_put', 'pine', 'second.md', 'second, anew\n');
  await other.call('repo_put', 'pine', 'README.md', '# pine, anew\n');
  await expect(editor).toHaveValue('# pine, anew\n');
  await page.waitForTimeout(800);
  expect(await same!.evaluate((e) => e.isConnected), 'the very paper, past the moment a file gone is given').toBe(true);
  await expect(editor).toBeFocused();
  await app.forge.show('second.md');
  await expect(app.forge.editor('second.md')).toHaveValue('second, anew\n');

  // Really gone, it goes, and so does its line.
  await other.call('repo_remove', 'pine', 'second.md');
  await expect(app.forge.editor('second.md')).toHaveCount(0);
  await expect(app.forge.line('second.md')).toHaveCount(0);
});
