import {expect, test} from './fixtures.ts';

// Home: one's name and repos at the left, what there is to do today on the sheet, what was lately in hand beside it.
// Everything is written where it stands and kept as it is left, in this browser and, signed in, on the Remote.

test('what there is to do is written on the last line, one after another, and ticked', async ({app}) => {
  await app.rail.go('home');
  await app.home.add('Fix: the gate opens twice', 'Walk the north fence');
  await expect(app.home.next, 'the line stays for another').toBeFocused();
  const gate = app.home.item('the gate opens twice');
  await expect(gate.locator('.task-kind'), 'the word before the colon is its kind').toContainText('Fix');

  await app.home.mark(gate).click();
  await expect(app.home.mark(gate)).toHaveAttribute('aria-pressed', 'true');
  await expect(app.home.mark(gate)).toBeFocused();
  await app.home.title(app.home.item('Walk the north fence')).press('Shift+Enter');
  await app.page.keyboard.type('From the west post.');
  await app.page.keyboard.press('Escape');

  await app.page.reload();
  await app.settled();
  await expect(app.home.mark(gate)).toHaveAttribute('aria-pressed', 'true');
  await expect(app.home.items).toHaveCount(2);
});

test('a note is kept as it is left, a title is put back by Escape, and one emptied goes', async ({app}) => {
  await app.rail.go('home');
  await app.home.add('Walk the north fence', 'Call the farm');
  const walk = app.home.items.nth(0);
  await app.home.title(walk).press('Shift+Enter');
  await app.page.keyboard.type('From the west post.');
  await app.home.next.click();
  await expect(app.home.note(walk)).toHaveText('From the west post.');

  await app.home.title(walk).click();
  await app.page.keyboard.type(' now');
  await app.page.keyboard.press('Escape');
  await expect(app.home.title(walk)).toHaveText('Walk the north fence');

  const call = app.home.items.nth(1);
  await app.home.title(call).fill('');
  await app.page.keyboard.press('Backspace');
  await expect(app.home.todo).toContainText('Deleted');
  await app.home.todo.getByRole('button', {name: 'Undo'}).click();
  await expect(app.home.items).toHaveCount(2);
});

test('a task is moved, deleted and brought back by keys alone, and the done ones are cleared', async ({app}) => {
  await app.rail.go('home');
  await app.home.add('One', 'Two', 'Three');
  await app.home.title(app.home.item('Three')).press('Alt+ArrowUp');
  await expect(app.home.items.locator('.task-title')).toHaveText(['One', 'Three', 'Two']);
  await app.page.keyboard.press('ArrowUp');
  await expect(app.home.title(app.home.item('One'))).toBeFocused();
  await app.page.keyboard.press('Control+Enter');
  await expect(app.home.mark(app.home.item('One'))).toHaveAttribute('aria-pressed', 'true');
  await app.main.getByRole('button', {name: 'Clear done'}).click();
  await expect(app.home.items.locator('.task-title')).toHaveText(['Three', 'Two']);

  await app.home.of(app.home.item('Two'));
  await app.home.line('Delete').click();
  await expect(app.home.items).toHaveCount(1);
  await app.page.keyboard.press('Control+z');
  await expect(app.home.items.locator('.task-title')).toHaveText(['Three', 'Two']);
});

test('a task for later waits out of sight, and is done today after all', async ({app}) => {
  await app.rail.go('home');
  await app.home.add('Paint the gate');
  await app.home.of(app.home.item('Paint the gate'));
  await app.home.line('Later…').click();
  await app.home.line('Tomorrow').click();
  await expect(app.home.items).toHaveCount(0);
  await app.main.getByRole('button', {name: '1 later'}).click();
  const task = app.home.item('Paint the gate');
  await expect(task).toContainText('Tomorrow');
  await app.home.of(task);
  await app.home.line('Do it today').click();
  await expect(task).not.toContainText('Tomorrow');
});

test('a task becomes an issue of a repo, and Git opens at it', async ({app}) => {
  await app.newRepo.make('notes');
  await app.rail.go('home');
  await app.home.add('Fix: the gate opens twice');
  await app.home.of(app.home.item('the gate opens twice'));
  await app.home.line('Start an issue').click();
  await expect(app.git.row('the gate opens twice')).toHaveAttribute('aria-current', 'true');
  await expect(app.git.repoName).toHaveText('notes');
});

test('a task is linked to the file it is done in, and leads to its line', async ({app}) => {
  await app.newRepo.make('notes');
  await app.forge.write('gate.md', '# Gate\n\nwest\neast');
  await app.rail.go('home');
  await app.home.add('Check the gate');
  const task = app.home.item('Check the gate');
  await app.home.of(task);
  await app.home.line('Link a file…').click();
  await app.home.slip.getByRole('menuitem').first().click();
  await task.getByRole('button', {name: 'gate.md'}).click();
  await expect(app.forge.editor('gate.md')).toBeVisible();
});

test('what was lately in hand is beside the day, the repo said with it, and leads back', async ({app}) => {
  await app.newRepo.make('notes');
  await app.forge.write('gate.md', '# Gate');
  await app.rail.go('home');
  const row = app.home.lately.getByRole('button', {name: /gate\.md/});
  await expect(row).toContainText('notes');
  await row.click();
  await expect(app.forge.editor('gate.md')).toBeVisible();
});

test('a repo is renamed on its own line; deleting the only copy is asked there first', async ({app}) => {
  await app.newRepo.make('notes');
  await app.newRepo.make('fields');
  await app.rail.go('home');
  await app.home.of(app.home.repo('fields'));
  await app.home.line('Rename').click();
  const field = app.home.repos.locator('.name-in');
  await field.fill('notes');
  await field.press('Enter');
  await expect(app.home.repos.getByText('Taken')).toBeVisible();
  await field.fill('meadow');
  await field.press('Enter');
  await expect(app.home.repo('meadow')).toBeVisible();
  await expect(app.home.repo('fields')).toHaveCount(0);

  await app.home.of(app.home.repo('meadow'));
  await app.home.line('Delete').click();
  await expect(app.home.slip).toContainText('There is no other copy.');
  await app.page.keyboard.press('Escape');
  await expect(app.home.slip).toBeHidden();
  await expect(app.home.repo('meadow'), 'the keyboard is back where it was').toBeFocused();
  await app.home.of(app.home.repo('meadow'));
  await app.home.line('Delete').click();
  await app.answer(app.home.slip.getByRole('button', {name: 'Delete', exact: true}), app.home.slip);
  await expect(app.home.repo('meadow')).toHaveCount(0);
});

test('the name written on Home is the account’s, and the username is changed for everyone', async ({signedIn: app, another}) => {
  await app.rail.go('home');
  await app.me.name.fill('Ada of the Gates');
  await app.me.name.press('Enter');
  await app.me.open();
  await app.me.slip.locator('[data-deed="username"]').click();
  const name = `gates-${app.handle.slice(-8)}`, field = app.me.slip.getByRole('textbox', {name: 'Username'});
  await field.fill('No Spaces Here');
  await field.press('Enter');
  await expect(app.me.slip.getByRole('alert')).toContainText('small letters');
  await field.fill(name);
  await field.press('Enter');
  await expect(app.me.slip).toBeHidden();

  // Another device of the same account reads both; someone else writes to the new name.
  const bo = await another('Bo');
  await bo.inbox.writeTo(name, 'Found you');
  await app.page.reload();
  await app.settled();
  await expect(app.me.name).toHaveText('Ada of the Gates');
  await app.me.open();
  await expect(app.me.slip).toContainText(`@${name}`);
});

test('what was written and not yet kept when the page went is there at the next start', async ({app}) => {
  await app.rail.go('home');
  await app.home.next.click();
  await app.page.keyboard.type('Half a thought');
  await app.page.keyboard.press('Enter');
  await app.page.reload();
  await app.settled();
  await expect(app.home.item('Half a thought')).toBeVisible();
});

test('Home is come back to as far down as it was read', async ({app}) => {
  await app.rail.go('home');
  await app.home.add(...Array.from({length: 24}, (_, i) => `Task ${i + 1}`));
  await app.home.item('Task 3').scrollIntoViewIfNeeded();
  const at = () => app.main.evaluate((main) => Math.max(main.scrollTop, ...[...main.querySelectorAll('*')].map((el) => el.scrollTop), document.scrollingElement!.scrollTop));
  await app.home.next.scrollIntoViewIfNeeded();
  const was = await at();
  expect(was).toBeGreaterThan(0);
  await app.rail.go('runtime');
  await app.rail.go('home');
  await expect.poll(at).toBe(was);
});
