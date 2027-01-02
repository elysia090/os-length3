import {expect, test} from './fixtures.ts';

// Forge with a Remote: what is not committed yet is signed at the line's end and can be put back; one file saved on two
// devices is asked about where it is written, and nothing is lost until they choose.

test('what was written since the last commit is put back, and that is undone as easily', async ({signedIn: app}) => {
  await app.newRepo.make('hello');
  const was = await app.forge.editor('README.md').inputValue();
  expect(await app.file.revertable('hello', 'README.md'), 'as committed: nothing to put back').toBe(false);
  await app.forge.editFile('README.md', '# not wanted\n');
  await expect(app.forge.file('README.md')).toHaveAccessibleDescription('Changed, not committed yet');
  await app.file.revert('hello', 'README.md');
  await expect(app.forge.editor('README.md')).toHaveValue(was);
  await app.forge.index.getByRole('button', {name: 'Undo'}).click();
  await expect(app.forge.editor('README.md')).toHaveValue('# not wanted\n');
  await app.forge.write('notes.md');
  await expect(app.forge.file('notes.md')).toHaveAccessibleDescription('New, not committed yet');
});

test('a file saved on another device while written here is asked about, and the other one can be taken', async ({signedIn: app, another}) => {
  await app.newRepo.make('hello');
  await app.remote.open('Repos');
  await expect(app.remote.repo('hello')).toBeVisible();
  const laptop = await another('Ada');
  await laptop.rail.go('home');
  await laptop.home.repo('hello').click();
  await expect(laptop.forge.editor('README.md')).toBeVisible({timeout: 15_000});

  await app.forge.open('hello');
  await app.forge.writeOn('README.md', '# hello\n\nWritten here.\n');
  await laptop.forge.editFile('README.md', '# hello\n\nWritten on the laptop.\n');
  const ask = app.forge.changedElsewhere;
  await app.forge.lookUntil(ask);
  await expect(app.forge.editor('README.md'), 'nothing is decided for the person').toHaveValue('# hello\n\nWritten here.\n');
  await app.forge.writingDone();
  await ask.getByRole('button', {name: 'Compare'}).click();
  await expect(ask.getByText('Written on the laptop.')).toBeVisible();
  await ask.getByRole('button', {name: 'Keep the other'}).click();
  await expect(ask).toBeHidden();
  await expect(app.forge.editor('README.md')).toHaveValue('# hello\n\nWritten on the laptop.\n');
  await expect(app.forge.fileState('README.md')).toBeHidden();
});
