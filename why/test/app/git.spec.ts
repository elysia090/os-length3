import {expect, test} from './fixtures.ts';

// Git: what is to be done in a repo, one issue a file, and its work from Start to Merge. Each step is done where it
// stands in the index; what it changes is read on the paper, and what is said of it stands under that, on the desk.

test('an issue goes from written to merged, and is listed under Merged', async ({signedIn: app}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Fix: the gate opens twice', 'Both the timer and the button open it.');
  await expect(app.git.title).toHaveText(/the gate opens twice/);
  await app.git.step('Start').click();
  await expect(app.git.done('Start')).toBeVisible();
  await expect(app.git.paper).toContainText('Nothing has changed yet.');
  await app.git.paper.getByRole('button', {name: 'Write in Forge'}).click();
  await app.forge.editFile('README.md', '# notes\n\nThe button alone opens the gate.\n');

  await app.rail.go('git');
  await expect(app.git.foot).toContainText('Not committed yet');
  await expect(app.git.paper.locator('.git-sums')).toContainText('+');
  await app.git.step('Commit').click();
  await expect(app.git.foot).toContainText('Not submitted yet');
  await app.git.step('Submit').click();
  await app.git.foot.getByRole('button', {name: 'Approve', exact: true}).click();
  await app.git.step('Merge').click();
  await expect(app.git.paper.locator('.git-over')).toHaveText('Merged');

  await app.git.main_();
  await expect(app.git.paper.getByRole('button', {name: /the gate opens twice/})).toBeVisible();
  await expect(app.git.row('the gate opens twice'), 'done with, it leaves the index').toHaveCount(0);
  await app.rail.go('forge');
  await expect(app.forge.editor('README.md')).toHaveValue(/The button alone/);
});

test('what is said of a change goes to one version of it, and the next version is read before it is merged', async ({signedIn: app, another}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Feat: a list of gates');
  await app.git.handIn({path: 'README.md', text: '# notes\n\nwest\n'});
  await app.git.foot.getByRole('button', {name: 'Comment', exact: true}).click();
  await app.git.write_.locator('textarea').fill('The east one is missing.');
  await app.git.write_.locator('textarea').press('Control+Enter');
  await expect(app.git.paper).toContainText('The east one is missing.');

  // Another device of the same person hands in the next version.
  const laptop = await another('Ada');
  await laptop.forge.open('notes');
  await laptop.git.folder('notes');
  await laptop.git.take('a list of gates');
  // Forge shows main there: the work on it is taken up first.
  await laptop.git.of(laptop.git.title);
  await laptop.git.line('Resume').click();
  await expect(laptop.git.slip).toBeHidden();
  await laptop.rail.go('forge');
  await laptop.forge.editFile('README.md', '# notes\n\nwest\neast\n');
  await laptop.rail.go('git');
  await laptop.git.step('Commit').click();
  await laptop.git.step('Submit').click();
  await expect(laptop.git.foot).toContainText('Version 2');

  await app.comeBack();
  await expect(app.git.foot.getByRole('button', {name: 'Version 2', exact: true}).or(app.git.foot.getByText('Version 2', {exact: true}))).toBeVisible();
  await expect(app.git.diff, 'the version read stays until the next is asked for').not.toContainText('east');
  await app.git.foot.getByRole('button', {name: 'Version 2', exact: true}).click();
  await expect(app.git.diff).toContainText('east');
});

test('every open issue stays in the index while one is worked on, and the address leads back to each', async ({signedIn: app}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Fix: the gate');
  await app.git.write('notes', 'Feat: a map');
  await app.git.step('Start').click();
  await expect(app.git.done('Start')).toBeVisible();
  await app.git.row('the gate').click();
  await expect(app.git.title).toHaveText(/the gate/);
  await expect(app.git.row('a map')).toBeVisible();
  await app.page.goBack();
  await expect(app.git.title).toHaveText(/a map/);
  expect(new URL(app.page.url()).hash).toMatch(/^#\/git\/notes\//);
});

test('an issue is made, its details written and it renamed from the keyboard alone', async ({app}) => {
  await app.newRepo.make('notes');
  await app.git.folder('notes');
  await app.git.newIssue.focus();
  await app.page.keyboard.press('Enter');
  await app.page.keyboard.type('Fix: the gate');
  await app.page.keyboard.press('Enter');
  await expect(app.git.row('the gate')).toHaveAttribute('aria-current', 'true');
  await app.git.note.fill('It opens twice.');
  await app.git.note.press('Escape');

  await app.git.row('the gate').or(app.git.title).first().press('Shift+F10').catch(() => {});
  await app.git.of(app.git.title);
  await app.git.line('Rename').click();
  const field = app.git.title.locator('.name-in');
  await field.fill('Fix: the west gate');
  await field.press('Escape');
  await expect(app.git.title).toHaveText(/Fix: the gate|the gate/);
  await app.git.of(app.git.title);
  await app.git.line('Rename').click();
  await field.fill('Fix: the west gate');
  await field.press('Enter');
  await expect(app.git.title).toContainText('the west gate');
  await app.page.reload();
  await app.settled();
  await expect(app.git.title).toContainText('the west gate');
  await expect(app.git.note).toHaveValue('It opens twice.');
});

test('a new issue left with Escape makes nothing and goes back to where one was', async ({app}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Fix: the gate');
  await app.git.newIssue.click();
  await app.git.title.locator('.name-in').fill('never mind');
  await app.page.keyboard.press('Escape');
  await expect(app.git.title).toContainText('the gate');
  await expect(app.git.newIssue).toBeFocused();
  await expect(app.git.row('never mind')).toHaveCount(0);
});

test('details written and not left yet are kept through a reload', async ({app}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Fix: the gate');
  await app.git.note.click();
  await app.page.keyboard.type('Half a thought');
  await app.page.waitForTimeout(1200);
  await app.page.reload();
  await app.settled();
  await expect(app.git.note).toHaveValue('Half a thought');
});

test('an issue is closed at once, comes back with Undo, and later from the list under main', async ({app}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Fix: the gate');
  await app.git.of(app.git.title);
  await app.git.line('Close').click();
  await app.git.index.getByRole('button', {name: 'Undo'}).click();
  await expect(app.git.title).toContainText('the gate');
  await app.git.of(app.git.title);
  await app.git.line('Close').click();
  await app.git.main_();
  await app.git.paper.getByRole('button', {name: /the gate/}).click();
  await expect(app.git.paper.locator('.git-over')).toHaveText('Closed');
  await app.git.foot.getByRole('button', {name: 'Reopen'}).click();
  await expect(app.git.paper.locator('.git-over')).toHaveCount(0);
  await app.git.main_();
  await expect(app.git.row('the gate')).toBeVisible();
});

test('what is not committed on main is committed there, and asks for its words first', async ({signedIn: app}) => {
  await app.newRepo.make('notes');
  await app.forge.editFile('README.md', '# notes\n\nwest\n');
  await app.git.folder('notes');
  await expect(app.git.paper).toContainText('1 file is not committed.');
  await app.git.write_.getByRole('button', {name: 'Commit'}).click();
  await expect(app.git.write_.getByRole('alert')).toHaveText('Say what changed first.');
  const words = app.git.write_.getByRole('textbox', {name: 'What changed'});
  await expect(words).toBeFocused();
  await words.fill('Name the west gate');
  await words.press('Enter');
  await expect(app.git.paper).toContainText('Everything is committed.');
});

test('signed out, an issue is written and waits, and the way in is there', async ({app}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Fix: the gate');
  await expect(app.main.getByRole('heading', {name: 'Sign in to work on issues'})).toBeVisible();
});

test('lines picked out of a change are what the words are about, and lead back to those very lines', async ({signedIn: app}) => {
  await app.newRepo.make('notes');
  await app.forge.write('gates.md', 'north\neast\nsouth\nwest\n');
  await app.git.folder('notes');
  await app.git.write_.getByRole('textbox').fill('The gates');
  await app.git.write_.getByRole('textbox').press('Enter');
  await expect(app.git.paper).toContainText('Everything is committed.');
  await app.git.write('notes', 'Fix: the gates');
  await app.git.handIn({path: 'gates.md', text: 'north\neast, shut\nsouth, shut\nwest\nmiddle\n'});
  const line = (n: number) => app.git.diff.getByRole('button', {name: `Line ${n} of gates.md`, exact: true});
  await line(2).last().click();
  await line(3).last().click();
  await app.git.foot.getByRole('button', {name: 'Comment', exact: true}).click().catch(() => {});
  await expect(app.git.write_).toContainText('gates.md:2–3');
  const words = app.git.write_.locator('textarea');
  await words.fill('Shut both at once.');
  await words.press('Control+Enter');
  await expect(app.git.paper).toContainText('Shut both at once.');
  await app.git.paper.getByRole('button', {name: 'gates.md:2–3'}).click();
  await expect(line(2).last()).toBeInViewport();
  await expect(app.git.diff.locator('.diff-line.picked')).toHaveCount(2);

  // Copied, it is the lines' own words: no numbers, no signs.
  const copied = await app.git.diff.evaluate((el) => {
    const range = document.createRange(), data = new DataTransfer();
    range.selectNodeContents(el);
    getSelection()!.removeAllRanges();
    getSelection()!.addRange(range);
    el.dispatchEvent(new ClipboardEvent('copy', {clipboardData: data, bubbles: true, cancelable: true}));
    return data.getData('text/plain');
  });
  expect(copied.split('\n')).toEqual(['north', 'east', 'south', 'east, shut', 'south, shut', 'west', 'middle']);
});

test('a change turned down says so, and is handed in again as the next version', async ({signedIn: app}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Fix: the gate');
  await app.git.handIn({path: 'README.md', text: '# notes\n\nwest\n'});
  await app.git.foot.getByRole('button', {name: 'Reject', exact: true}).click();
  const words = app.git.write_.locator('textarea');
  if (await words.isVisible()) { await words.fill('Name all four.'); await words.press('Control+Enter'); }
  await expect(app.git.paper.locator('.git-over')).toHaveText('Rejected');
  await app.rail.go('forge');
  await app.forge.editFile('README.md', '# notes\n\nnorth, east, south, west\n');
  await app.rail.go('git');
  await app.git.step('Commit').click();
  await app.git.step('Submit').click();
  await expect(app.git.foot).toContainText('Version 2');
  await expect(app.git.paper.locator('.git-over')).toHaveCount(0);
});

test('a file of a change opens in Forge from its line, and Back comes to the same issue', async ({signedIn: app}) => {
  await app.newRepo.make('notes');
  await app.git.write('notes', 'Fix: the gate');
  await app.git.handIn({path: 'README.md', text: '# notes\n\nwest\n'});
  await app.git.diff.getByRole('button', {name: 'README.md', exact: true}).click();
  await expect(app.forge.editor('README.md')).toHaveValue('# notes\n\nwest\n');
  await app.page.goBack();
  await expect(app.git.title).toContainText('the gate');
});
