import {expect, test} from './fixtures.ts';

// A thread's guests: someone outside the server, let in by a link one of its people passes on, who writes there under a
// name of their own, signed in or not, and is led back to it when they come back.

test('a guest writes by a link, and is led back to the thread from Home', async ({app, another}) => {
  const ada = await another('Ada');
  await ada.server.make('Trip');
  await ada.server.of(ada.server.thread('general'));
  await ada.server.line('Take guests').click();
  await expect(ada.server.slip).toContainText('Anyone can read general, signed in or not.');
  await ada.answer(ada.server.slip.getByRole('button', {name: 'Take guests'}), ada.server.slip);
  await ada.main.getByRole('button', {name: 'Invite a guest…'}).click();
  const link = await ada.main.locator('.guest-url').textContent();

  // Opened by the link, signed out: the name to write as, then a post as a guest.
  await app.page.goto(link!);
  await app.main.getByRole('textbox', {name: 'Your name here'}).fill('Cy');
  await app.main.getByRole('button', {name: 'Join', exact: true}).click();
  await app.server.post('Hello from a guest');
  await ada.server.go('general');
  await expect(ada.server.post_('Hello from a guest')).toBeVisible();

  // Come back another day: Home leads to the thread, from what waits there.
  await app.page.reload();
  await app.settled();
  await app.rail.go('home');
  await app.home.lately.getByRole('button', {name: /general/}).click();
  await expect(app.server.write).toHaveAttribute('placeholder', 'Write as Cy…');
  await expect(app.server.post_('Hello from a guest')).toBeVisible();

  // No longer taken, it is said first what ends.
  await ada.server.of(ada.server.thread('general'));
  await ada.server.line('Members only').click();
  await expect(ada.server.slip).toContainText('Its guests can no longer write in it');
  await ada.server.slip.getByRole('button', {name: 'Cancel'}).click();
});
