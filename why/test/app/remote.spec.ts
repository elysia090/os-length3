import {expect, test} from './fixtures.ts';

// The Remote, signed in: each repo on its row with where it stands, and everything done with it in its menu. What takes
// it off the Remote is asked there, with its name written out.

const off = async (app: import('./app.ts').App, deed: string, typed = 'hello') => {
  await app.remote.deeds('hello');
  await app.remote.line(deed).click();
  await app.remote.slip.getByRole('textbox', {name: 'Repo name'}).fill(typed);
};

test('a repo is taken off the Remote once its name is written, held there, and put back on', async ({signedIn: app}) => {
  await app.newRepo.make('hello');
  await app.remote.open('Repos');
  await expect(app.remote.repo('hello')).toContainText('Also on the Remote');

  await app.remote.deeds('hello');
  await app.remote.line('Take off the Remote').click();
  const name = app.remote.slip.getByRole('textbox', {name: 'Repo name'});
  await expect(name).toBeFocused();
  await app.page.keyboard.press('Escape');
  await expect(app.remote.slip).toBeHidden();
  await expect(app.remote.repo('hello')).toContainText('Also on the Remote');

  await off(app, 'Take off the Remote', 'Hello');
  const says = app.remote.slip.getByRole('alert'), go = app.remote.slip.getByRole('button', {name: 'Turn off'});
  await expect(async () => { await go.click({timeout: 1000}); await expect(says).not.toBeEmpty({timeout: 300}); }).toPass({intervals: [100]});
  await expect(says).toHaveText('Write “hello” to go on.');
  await expect(name).toBeFocused();

  await name.fill('hello');
  await app.answer(go, app.remote.slip);
  await expect(app.remote.repo('hello')).toContainText('Off the Remote, which holds it until');
  await app.remote.deeds('hello');
  await app.remote.line('Keep on the Remote again').click();
  await expect(app.remote.repo('hello')).toContainText('Also on the Remote');
});

test('a repo is shown in a server from its menu, and no longer at the next press', async ({signedIn: app}) => {
  await app.newRepo.make('hello');
  await app.server.make('Trip');
  await app.remote.open('Repos');
  await app.remote.deeds('hello');
  await app.remote.line('Show in…').click();
  const trip = app.remote.slip.getByRole('menuitemcheckbox', {name: 'Trip'});
  await expect(trip).not.toBeChecked();
  await trip.click();
  await expect(trip).toBeChecked();
  await expect(trip).toBeFocused();
  await trip.click();
  await expect(trip).not.toBeChecked();
});

test('deleted from Storage, a repo the Remote has goes from here and is held there', async ({signedIn: app}) => {
  await app.newRepo.make('hello');
  await app.newRepo.make('notes');
  await app.runtime.open('Storage');
  await expect(app.runtime.room.getByRole('checkbox', {name: 'Free hello'})).toBeVisible();
  await app.runtime.deeds('hello');
  await app.runtime.line('Delete').click();
  await expect(app.runtime.slip).toContainText('Deletes hello here and on the Remote, which keeps it for 30 days.');
  await app.runtime.slip.getByRole('textbox', {name: 'Repo name'}).fill('hello');
  await app.answer(app.runtime.slip.getByRole('button', {name: 'Delete', exact: true}), app.runtime.slip);
  await expect(app.runtime.repo('hello')).toHaveCount(0);
  await app.remote.open('Repos');
  await expect(app.remote.repo('hello')).toContainText('Off the Remote, which holds it until');
});

test('opened by the app at a repo, the browser asks at its row, and says to go back once it is done', async ({signedIn: app}) => {
  await app.newRepo.make('hello');
  await app.remote.open('Repos');
  await expect(app.remote.repo('hello')).toContainText('Also on the Remote');
  await app.page.goto('/?account=off&repo=hello');
  const name = app.remote.slip.getByRole('textbox', {name: 'Repo name'});
  await expect(name).toBeFocused();
  expect(new URL(app.page.url()).search, 'what was asked is out of the address').toBe('');
  await name.fill('hello');
  await app.answer(app.remote.slip.getByRole('button', {name: 'Turn off'}), app.remote.slip);
  await expect(app.main.getByRole('status').filter({hasText: 'Done. Back in the app, it shows.'})).toBeVisible();

  await app.page.goto('/?account=off&repo=elsewhere');
  await expect(app.main.getByRole('status').filter({hasText: 'elsewhere is not there any more'})).toBeVisible();
  await expect(app.remote.slip).toBeHidden();
});

test('a device is let in by the code it shows, and is among the devices once it comes', async ({signedIn: app, playwright}) => {
  // why asks the Remote to join, as `why remote login` does (a client of its own, no browser's cookies), and shows its code.
  const why = await playwright.request.newContext({baseURL: process.env.SELFTEST_REMOTE});
  const asked = await why.post('/api/auth/device/code', {data: {client_id: 'why'}});
  expect(asked.ok(), await asked.text()).toBe(true);
  const {device_code, user_code} = await asked.json() as {device_code: string; user_code: string};
  await app.remote.open('Devices');
  const join = app.main.getByRole('region', {name: 'Another device'}), code = join.getByRole('textbox');
  await code.fill('WRONG123');
  await code.press('Enter');
  await expect(join.getByRole('alert')).toBeVisible();
  await expect(join).not.toContainText(/invalid_request|expired_token/);
  await code.fill(user_code);
  await code.press('Enter');
  await expect(join).toContainText('why, in a terminal asks to come in');
  await join.getByRole('button', {name: 'Let it in'}).click();
  await expect(join.getByRole('button', {name: 'Let in another'})).toBeVisible();
  const token = await why.post('/api/auth/device/token', {data: {grant_type: 'urn:ietf:params:oauth:grant-type:device_code', device_code, client_id: 'why'}});
  expect(token.ok(), await token.text()).toBe(true);
  await expect(app.main.getByRole('button', {name: /^Sign out /})).toHaveCount(1);
  await why.dispose();
});

test('another device of one’s own is signed out from Devices, and finds itself signed out', async ({signedIn: app, another}) => {
  const laptop = await another('Ada');
  await app.remote.open('Devices');
  const out = app.main.getByRole('button', {name: /^Sign out /});
  await expect(out, 'this one has nothing to press').toHaveCount(1);
  await out.click();
  await expect(app.remote.slip).toContainText('It is signed out at once.');
  await app.answer(app.remote.slip.getByRole('button', {name: 'Sign out', exact: true}), app.remote.slip);
  await expect(out).toHaveCount(0);
  await laptop.page.reload();
  await laptop.rail.go('remote');
  await expect(laptop.main.getByRole('region', {name: /^Sign in/})).toBeVisible();
});
