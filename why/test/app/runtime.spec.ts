import {expect, test} from './fixtures.ts';

// Runtime: what this device holds and what its Prompts run with. What is ticked in Storage is freed together; a
// dotfile is kept as it is written; the Agent's key is given once and never shown whole again.

test('what this device holds adds up to the number over it, and what must stay has no box', async ({app}) => {
  await app.newRepo.make('hello');
  await app.runtime.open('Storage');
  await expect(app.runtime.room.getByRole('heading', {level: 2})).toHaveText(/\d.* (?:KB|MB|GB)$/);
  await expect(app.runtime.repo('hello')).toContainText('Only on this device');
  await expect(app.runtime.room.getByRole('checkbox'), 'nothing here has another copy').toHaveCount(0);
  await expect(app.runtime.room.getByRole('button', {name: /^Free/})).toBeHidden();
});

test('what is ticked goes together, comes under Only on the Remote, and comes back from there', async ({signedIn: app}) => {
  for (const name of ['hello', 'notes', 'garden']) await app.newRepo.make(name);
  await app.runtime.open('Storage');
  const tick = (name: string) => app.runtime.room.getByRole('checkbox', {name: `Free ${name}`, exact: true});
  await tick('hello').click();
  await tick('notes').click();
  await expect(tick('hello')).toBeChecked();
  const free = app.runtime.room.getByRole('button', {name: /^Free \d/});
  await free.click();
  await expect(app.runtime.room.getByRole('status').filter({hasText: 'freed.'})).toBeVisible();
  const away = app.runtime.room.getByRole('region', {name: 'Only on the Remote'});
  await expect(away.getByRole('button', {name: 'hello', exact: true})).toBeVisible();
  await expect(away.getByRole('button', {name: 'notes', exact: true})).toBeVisible();
  await expect(app.runtime.repo('garden').getByRole('checkbox')).not.toBeChecked();

  await app.runtime.of(away.locator('.ledger-row', {hasText: 'hello'}));
  await app.runtime.line('Bring here').click();
  await expect(app.runtime.room.getByRole('checkbox', {name: 'Free hello', exact: true})).toBeVisible();
});

test('a repo opened from Storage is in Forge, and Back comes to Storage', async ({app}) => {
  await app.newRepo.make('hello');
  await app.newRepo.make('notes');
  await app.runtime.open('Storage');
  await app.runtime.room.getByRole('button', {name: 'hello', exact: true}).click();
  await expect(app.forge.repoName).toHaveText('hello');
  await app.page.goBack();
  await expect(app.runtime.part('Storage')).toHaveAttribute('aria-current', 'true');
});

test('a repo with no other copy is deleted only once its row has been answered', async ({app}) => {
  await app.newRepo.make('hello');
  await app.newRepo.make('notes');
  await app.runtime.open('Storage');
  await app.runtime.deeds('hello');
  await app.runtime.line('Delete').click();
  await expect(app.runtime.slip).toContainText('There is no other copy.');
  await app.page.keyboard.press('Escape');
  await expect(app.runtime.repo('hello')).toBeVisible();
  await app.runtime.deeds('hello');
  await app.runtime.line('Delete').click();
  await app.answer(app.runtime.slip.getByRole('button', {name: 'Delete', exact: true}), app.runtime.slip);
  await expect(app.runtime.repo('hello')).toHaveCount(0);
  await expect(app.runtime.repo('notes')).toBeVisible();
});

test('a dotfile is made on the last line, kept as it is written, and there after a reload', async ({app}) => {
  await app.runtime.open('Dotfiles');
  const names = app.runtime.room.locator('.dot-names'), text = app.runtime.room.locator('.dot-text');
  const make = async (name: string) => {
    await names.getByRole('button', {name: 'New dotfile…'}).click();
    await names.getByRole('textbox').fill(name);
    await names.getByRole('textbox').press('Enter');
  };
  await make('bashrc');
  await expect(names.getByRole('button', {name: '.bashrc', exact: true})).toHaveAttribute('aria-current', 'true');
  await expect(text).toBeFocused();
  await app.page.keyboard.type('alias ll="ls -l"');

  // Another begun at once: what was being written is kept all the same.
  await make('.gitconfig');
  await expect(text).toHaveValue('');
  await make('.bashrc');
  await expect(names.getByRole('alert')).toHaveText('Taken');
  await app.page.keyboard.press('Escape');
  await make('.a b');
  await expect(names.getByRole('alert')).toContainText('A dotfile’s name is a dot');
  await app.page.keyboard.press('Escape');

  await app.page.reload();
  await app.settled();
  await names.getByRole('button', {name: '.bashrc', exact: true}).click();
  await expect(text).toHaveValue('alias ll="ls -l"');
});

test('a dotfile deleted goes at once and comes back with what was in it; renamed, it keeps it', async ({app}) => {
  await app.runtime.open('Dotfiles');
  const names = app.runtime.room.locator('.dot-names'), text = app.runtime.room.locator('.dot-text');
  await names.getByRole('button', {name: 'New dotfile…'}).click();
  await names.getByRole('textbox').fill('.vimrc');
  await names.getByRole('textbox').press('Enter');
  await text.fill('set number');
  const line = names.locator('.index-line', {hasText: '.vimrc'});
  await app.runtime.of(line);
  await app.runtime.line('Delete').click();
  await names.getByRole('button', {name: 'Undo'}).click();
  await expect(text).toHaveValue('set number');
  await app.runtime.of(line);
  await app.runtime.line('Rename').click();
  await names.getByRole('textbox').fill('.exrc');
  await names.getByRole('textbox').press('Enter');
  await expect(names.getByRole('button', {name: '.exrc', exact: true})).toHaveAttribute('aria-current', 'true');
  await expect(text).toHaveValue('set number');
  await expect(line).toHaveCount(0);
});

test('what a Prompt can run in says its version, and that it is here', async ({app}) => {
  await app.runtime.open('Environments');
  for (const name of [/^Ubuntu \d/, /^Debian \d/]) await expect(app.runtime.room.getByText(name)).toBeVisible();
});

test('the Agent’s key is never shown as it is typed, and a part come back to keeps its place', async ({app}) => {
  await app.runtime.open('Agent');
  const key = app.runtime.room.getByRole('textbox', {name: 'The Agent’s key'});
  await expect(key).toHaveAttribute('type', 'password');
  await app.runtime.part('Agent').focus();
  await app.page.keyboard.press('ArrowUp');
  await expect(app.runtime.part('Dotfiles')).toBeFocused();
  await app.page.keyboard.press('Enter');
  await expect(app.runtime.part('Dotfiles')).toHaveAttribute('aria-current', 'true');
  await app.rail.go('git');
  await app.rail.go('runtime');
  await expect(app.runtime.part('Dotfiles')).toHaveAttribute('aria-current', 'true');
});
