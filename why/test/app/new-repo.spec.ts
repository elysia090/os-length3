import {expect, test} from './fixtures.ts';

// A repo is made on the index's last line: its name, and it is there, its README open to write in.

test('a repo takes its name where it will stand, and opens at its README', async ({app}) => {
  await app.newRepo.make('notes');
  await expect(app.forge.editor('README.md')).toHaveValue(/^# notes/);
  await expect(app.forge.editor('README.md'), 'ready to write').toBeFocused();
  await app.rail.go('git');
  await expect(app.git.repoName).toHaveText('notes');
  await app.rail.go('home');
  await expect(app.home.repo('notes')).toBeVisible();
});

test('a name it cannot have is said where it is written, which stays; Escape leaves nothing made', async ({app}) => {
  await app.newRepo.make('notes');
  await app.newRepo.fill('notes');
  await expect(app.newRepo.problem).toHaveText('Taken');
  await expect(app.newRepo.field).toHaveText('notes');
  await expect(app.newRepo.field).toBeFocused();
  await app.newRepo.field.fill('field notes/1');
  await app.newRepo.field.press('Enter');
  await expect(app.newRepo.problem).toContainText('Letters, digits, . _ and - only');
  await expect(app.newRepo.field).toHaveAttribute('aria-invalid', 'true');
  await app.newRepo.field.press('Escape');
  await expect(app.newRepo.field).toHaveCount(0);
  await expect(app.newRepo.line.locator('.index-row')).toBeFocused();
  await expect(app.home.repos.locator('[data-repo]')).toHaveCount(1);
});

for (const place of ['forge', 'git'] as const) {
  test(`with no repo at all, ${place} offers to make the first`, async ({app}) => {
    await app.rail.go(place);
    await app.main.getByRole('button', {name: 'New repo…'}).first().click();
    await app.main.locator('.name-in').fill('first');
    await app.page.keyboard.press('Enter');
    await expect(app.main.getByText('first', {exact: true}).first()).toBeVisible();
    await app.rail.go('home');
    await expect(app.home.repo('first')).toBeVisible();
  });
}
