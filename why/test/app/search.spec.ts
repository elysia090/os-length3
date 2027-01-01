import {expect, test} from './fixtures.ts';

// Search: the desk cleared, one line to write on, and under it what was found, wherever it is. The keyboard never
// leaves the line; Back is a step back to what was being done.

test('what is written finds files, lines, issues and to-dos, each under its place, and the first opens with Enter', async ({app}) => {
  await app.newRepo.make('garden');
  await app.forge.write('notes/gate.md', 'one\ntwo\nthe west gate\n');
  await app.rail.go('home');
  await app.home.add('Fix: oil the gate');
  await app.git.write('garden', 'Fix: the gate opens twice');
  await app.search.find('gate');
  await expect(app.search.screen.getByRole('group', {name: 'Forge', exact: true})).toContainText('gate.md');
  await expect(app.search.screen.getByRole('group', {name: 'Git', exact: true})).toContainText('opens twice');
  await expect(app.search.screen.getByRole('group', {name: 'Home', exact: true})).toContainText('oil the gate');
  // Where one is comes first.
  await expect(app.search.rows.first()).toContainText('opens twice');
  await expect(app.search.rows.first()).toHaveAttribute('aria-selected', 'true');

  await app.search.find('west');
  await expect(app.search.rows).toHaveCount(1);
  await app.page.keyboard.press('Enter');
  await expect(app.search.screen).toBeHidden();
  const editor = app.forge.editor('notes/gate.md');
  await expect(editor).toBeFocused();
  expect(await editor.evaluate((e: HTMLTextAreaElement) => e.value.slice(0, e.selectionStart)), 'the caret after the word found').toBe('one\ntwo\nthe west');

  await app.page.goBack();
  await expect(app.search.field).toHaveValue('west');
  await app.page.keyboard.press('Escape');
  await expect(app.git.title).toContainText('the gate opens twice');
});

test('the arrows go along what was found and the keyboard stays on the line', async ({app}) => {
  await app.newRepo.make('garden');
  await app.forge.write('a.md', 'gate one\n');
  await app.forge.write('b.md', 'gate two\n');
  await app.search.find('gate');
  await expect(app.search.rows).toHaveCount(2);
  await app.page.keyboard.press('ArrowDown');
  await expect(app.search.rows.nth(1)).toHaveAttribute('aria-selected', 'true');
  await expect(app.search.field).toBeFocused();
  await expect(app.search.field).toHaveAttribute('aria-activedescendant', (await app.search.rows.nth(1).getAttribute('id'))!);
  await app.page.keyboard.press('ArrowUp');
  await app.page.keyboard.press('ArrowUp');
  await expect(app.search.rows.first()).toHaveAttribute('aria-selected', 'true');
  // A pointer that only passes over does not take the choice from the next key for good: what is lit is what opens.
  await app.search.rows.nth(1).click();
  await expect(app.forge.editor('b.md')).toBeVisible();
});

test('a dot shows one place’s alone, pressed again all of them, and says how many there are', async ({app}) => {
  await app.newRepo.make('garden');
  await app.forge.write('gate.md', 'shut\n');
  await app.git.write('garden', 'Fix: the gate');
  await app.search.find('gate');
  const forge = app.search.dot('forge'), git = app.search.dot('git');
  await expect(forge).toHaveAccessibleName('Forge, 1 found');
  await expect(app.search.dot('inbox')).toHaveAccessibleName('Inbox, 0 found');
  await git.click();
  await expect(git).toHaveAttribute('aria-pressed', 'true');
  await expect(app.search.rows).toHaveCount(1);
  await expect(app.search.field, 'one goes on writing').toBeFocused();
  await git.click();
  await expect(app.search.rows).toHaveCount(2);
  // From the keyboard alone: on along the dots, and back to the line.
  await app.page.keyboard.press('Tab');
  await app.page.keyboard.press('Tab');
  await expect(app.search.dot('home')).toBeFocused();
  await app.page.keyboard.press('ArrowRight');
  await expect(forge).toBeFocused();
  await app.page.keyboard.press('Enter');
  await expect(app.search.rows).toHaveCount(1);
});

test('a word written wrong is looked for as it was meant, and says so; nothing at all says that', async ({app}) => {
  await app.newRepo.make('garden');
  await app.forge.write('gate.md', 'the greenhouse is shut\n');
  await app.search.find('grenhouse');
  await expect(app.search.said).toContainText('No “grenhouse”. Showing “greenhouse”.');
  await expect(app.search.rows).toHaveCount(1);
  await app.search.find('zzzzqqq');
  await expect(app.search.rows).toHaveCount(0);
  await expect(app.search.said).toContainText('zzzzqqq');
});

test('before a word is written the desk is bare; the line pressed again offers what was lately in hand', async ({app}) => {
  await app.newRepo.make('garden');
  await app.forge.write('gate.md', 'shut\n');
  await app.search.open();
  await expect(app.search.rows).toHaveCount(0);
  await app.search.field.click();
  await expect(app.search.rows.first()).toBeVisible();
  await app.search.close();
  // Pressed on the bare desk, one is back at work.
  await app.main.getByRole('button', {name: 'Search', exact: true}).click();
  await expect(app.search.field).toBeFocused();
  await app.page.mouse.click(5, 300);
  await expect(app.search.screen).toBeHidden();
  await expect(app.forge.editor('gate.md')).toBeVisible();
});

test('what people said is found too, in the thread and the conversation it was said in', async ({signedIn: app, another}) => {
  await app.server.make('Trip');
  await app.server.post('The ferry leaves at nine');
  const bo = await another('Bo');
  await bo.inbox.begin(app.handle);
  await bo.inbox.send('Did you book the ferry?');
  await app.rail.go('inbox');
  await app.comeBack();
  await expect(app.inbox.conversation(bo.person)).toBeVisible();
  await app.search.find('ferry');
  await expect(app.search.screen.getByRole('group', {name: 'Server', exact: true})).toContainText('leaves at nine');
  await expect(app.search.screen.getByRole('group', {name: 'Inbox', exact: true})).toContainText('book the ferry');
  await app.search.rows.filter({hasText: 'leaves at nine'}).click();
  await expect(app.main).toHaveAttribute('data-place', 'server');
  await expect(app.main.getByText('The ferry leaves at nine')).toBeInViewport();
});
