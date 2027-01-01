import {expect, personName, test} from './fixtures.ts';

// Signing in and out: the first thing met on the Remote, and the way out again. Each test here goes through the
// provider's own pages, as a person does; other specs' `signedIn` is signed in over HTTP.

const card = (app: import('./app.ts').App) => app.main.getByRole('region', {name: /^Sign in/});
const way = (app: import('./app.ts').App) => card(app).getByRole('button', {name: 'Continue with Development'});

test('signing in through a provider shows the Remote as one’s own, and no script can read what proves it', async ({app}, info) => {
  await app.rail.go('remote');
  await expect(way(app)).toBeVisible();
  await app.signIn(personName(info));
  await expect(app.remote.part('Repos')).toHaveAttribute('aria-current', 'true');
  await expect(app.remote.room).toContainText(`for ${personName(info)}`);
  await app.remote.open('Devices');
  await expect(app.remote.room).toContainText('This device');

  // A cookie no script reads, and nothing the page keeps holds it.
  const cookie = (await app.page.context().cookies()).find((c) => /\.session_token$/.test(c.name));
  expect(cookie?.httpOnly, 'the session is an HttpOnly cookie').toBe(true);
  const [session, signature] = decodeURIComponent(cookie!.value).split('.') as [string, string];
  expect(signature.length).toBeGreaterThan(20);
  const kept = await app.kept();
  expect(kept.includes(session), 'which session this is, the page knows (what it keeps was read)').toBe(true);
  expect(kept.includes(signature), 'what proves it is in nothing the page keeps').toBe(false);
});

test('a Remote that is away is said to be, never that it offers nothing, and is found again', async ({app}) => {
  // As a host's fallback or a gateway answers while the Remote is down: a page, and a 503 with no reply of its own.
  let answer: 'page' | 'busy' | 'ok' = 'page';
  await app.page.route('**/v1/about', (r) => (answer === 'ok' ? r.continue()
    : answer === 'page' ? r.fulfill({status: 200, contentType: 'text/html', body: '<!doctype html><html></html>'})
    : r.fulfill({status: 503, contentType: 'text/plain', body: 'upstream connect error'})));
  await app.page.route('**/v1/open', (r) => (answer === 'ok' ? r.continue() : r.fulfill({status: 200, contentType: 'text/html', body: '<!doctype html>'})));
  await app.open();
  await app.rail.go('remote');
  const again = card(app).getByRole('button', {name: 'Try again'});
  await expect(again).toBeVisible();
  await expect(card(app)).not.toContainText(/JSON|<!doctype|upstream/);
  await app.rail.go('server');
  await expect(app.main).not.toContainText(/JSON|<!doctype/);
  await app.rail.go('remote');
  answer = 'busy';
  await again.click();
  await expect(card(app)).toContainText('503');
  answer = 'ok';
  await again.click();
  await expect(way(app)).toBeVisible();
});

test('signing out says what stays here; Take off and sign out takes off what the Remote has, and it all comes back', async ({app}, info) => {
  await app.signIn(personName(info));
  await app.newRepo.make('garden');
  await app.rail.go('home');
  await app.home.add('Buy: seeds');
  await (await app.me.open()).locator('[data-deed="sign-out"]').click();
  await expect(app.me.slip).toContainText('stay');
  await app.page.keyboard.press('Escape');
  await expect(app.home.repo('garden')).toBeVisible();

  await app.me.signOut('Take off and sign out');
  await expect(app.home.repo('garden')).toHaveCount(0);
  await expect(app.main).not.toContainText('seeds');
  await app.signIn(personName(info));
  await app.rail.go('home');
  await expect(app.home.repo('garden')).toBeVisible();
  await expect(app.main.getByRole('region', {name: 'Today'})).toContainText('seeds');
});

test('the first time it is a provider, with a passkey offered after it; the next time the passkey comes first', async ({app}, info) => {
  await app.rail.go('remote');
  await expect(way(app)).toBeVisible();
  await expect(card(app).getByRole('button', {name: /passkey/})).toHaveCount(0);
  await app.signIn(personName(info));
  const offer = app.main.getByRole('region', {name: 'Passkey'});
  await offer.getByRole('button', {name: 'Add a passkey'}).click();
  await expect(offer.getByRole('status')).toHaveText('Added. Next time, it is all you need.');
  await app.remote.open('Sign-in');
  await expect(app.remote.room).toContainText('1 passkey opens this account');

  await app.me.signOut();
  await app.rail.go('remote');
  await expect(card(app).getByRole('button').first()).toHaveText('Sign in with a passkey');
  await expect(way(app), 'for a passkey lost').toBeVisible();
  await card(app).getByRole('button', {name: 'Sign in with a passkey'}).click();
  await expect(app.remote.part('Repos')).toBeVisible();
});

test('a passkey put off for later is not offered again, and is made under Sign-in', async ({app}, info) => {
  await app.signIn(personName(info));
  const offer = app.main.getByRole('region', {name: 'Passkey'});
  await offer.getByRole('button', {name: 'Later'}).click();
  await expect(offer).toBeHidden();
  await app.remote.open('Devices');
  await app.remote.open('Repos');
  await expect(app.remote.room).toContainText('Kept on');
  await expect(offer).toBeHidden();
  await app.remote.open('Sign-in');
  await expect(app.remote.room.getByRole('button', {name: 'Add a passkey'})).toBeVisible();
});

test('called off at the provider, the card says so by its name and is there to try again', async ({app}, info) => {
  await app.rail.go('remote');
  await way(app).click();
  await app.atProvider(personName(info), 'Cancel');
  await app.settled();
  await expect(card(app).getByRole('alert')).toContainText('Development');
  await way(app).click();
  await app.atProvider(personName(info));
  await app.settled();
  await expect(app.remote.part('Repos')).toBeVisible();
});

test('what the address says of a failed sign-in is not shown: its words are anyone’s to write', async ({app}) => {
  await app.page.goto('/?sign-in-failed&error=access_denied');
  await app.settled();
  await expect(card(app).getByRole('alert')).not.toBeEmpty();
  await expect(way(app)).toBeVisible();
  await app.page.goto('/?sign-in-failed&error=x&error_description=Your%20account%20is%20locked');
  await app.settled();
  await expect(app.main).not.toContainText('locked');
});

test('signing in from the Inbox comes back to the Inbox', async ({app}, info) => {
  await app.newRepo.make('draft');
  await app.rail.go('inbox');
  await expect(app.inbox.newMessage).toHaveCount(0);
  await expect(app.main.getByText('draft').filter({visible: true})).toHaveCount(0);
  await way(app).click();
  await app.atProvider(personName(info));
  await app.settled();
  await expect(app.main).toHaveAttribute('data-place', 'inbox');
  await expect(app.inbox.newMessage).toBeVisible();
});

test('a device’s code that cannot be used says what that means, with the field there for another', async ({signedIn: app}) => {
  await app.page.goto('/?device&user_code=WRONG123');
  await expect(app.page.getByRole('alert')).toHaveText('No device waits with this code. It may have run out: the device can show a new one.');
  await expect(app.page.getByText(/invalid_request|expired_token/)).toHaveCount(0);
  await expect(app.page.getByRole('textbox', {name: 'The device’s code'})).toHaveValue('WRONG123');
});
