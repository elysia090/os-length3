import {expect, test} from './fixtures.ts';
import type {App} from './app.ts';

// Server: people one knows, on the Remote. A thread is a talk and the things to do kept beside it, and both are what the
// Remote keeps (they are there when it is opened again). Someone is added by name and asked in their Inbox; once they
// accept they are in. What others write and one has not read is marked on Server's tab and on the thread's line; what one
// half wrote stays with its thread.

test.beforeEach(async ({signedIn: app}) => { await app.server.make('Trip'); });

/** Bo, added to Trip by its maker: asked in Bo's Inbox, in once Bo accepts. */
async function addBo(ada: App, another: (who: string) => Promise<App>): Promise<App> {
  const bo = await another('Bo');
  await ada.server.add(bo.handle);
  await expect(ada.main.getByRole('status').filter({hasText: 'once they accept, in their Inbox.'})).toBeVisible();
  await bo.rail.go('inbox');
  await bo.inbox.conversation(ada.person).click();
  await expect(bo.inbox.letters).toContainText('You are invited to join Trip.');
  await bo.main.getByRole('button', {name: 'Accept'}).click();
  await expect(bo.main.getByRole('button', {name: 'Accept'})).toBeHidden();
  return bo;
}

test('a thread is named where its heading will stand, and what is posted in it is kept', async ({signedIn: app}) => {
  await app.server.makeThread('Packing');
  await expect(app.server.write, 'made, it is ready to write in').toBeFocused();
  await app.server.post('Who brings the tent?');
  await app.page.reload();
  await app.settled();
  await expect(app.server.head).toHaveText('Packing');
  await expect(app.server.post_('Who brings the tent?')).toBeVisible();
});

test('a name that is taken is refused where it is written, and Escape goes back to the thread one was in', async ({signedIn: app}) => {
  await app.server.index.locator('.index-next').click();
  const field = app.server.head.locator('.name-in');
  await field.fill('general');
  await field.press('Enter');
  await expect(app.main.getByRole('alert').filter({hasText: 'There is a “general” already.'})).toBeVisible();
  await expect(field).toHaveText('general');
  await field.press('Escape');
  await expect(app.server.head).toHaveText('general');
  await expect(app.server.thread('general')).toBeFocused();
});

test('a thread is renamed on its own line and deleted at once, with the way back where it stood', async ({signedIn: app}) => {
  await app.server.makeThread('Packing');
  await app.server.of(app.server.thread('Packing'));
  await app.server.line('Rename').click();
  const field = app.server.index.locator('.name-in');
  await field.fill('general');
  await field.press('Enter');
  await expect(app.server.index.getByText('Taken')).toBeVisible();
  await field.fill('Food');
  await field.press('Enter');
  await expect(app.server.thread('Food')).toBeVisible();
  await expect(app.server.head).toHaveText('Food');

  await app.server.of(app.server.thread('Food'));
  await app.server.line('Delete').click();
  await expect(app.server.index.getByText('Deleted')).toBeVisible();
  await app.server.index.getByRole('button', {name: 'Undo'}).click();
  await expect(app.server.thread('Food')).toBeVisible();
});

test('what is half written stays with its thread, through another thread and another place', async ({signedIn: app}) => {
  await app.server.makeThread('Packing');
  await app.server.write.fill('Bring the');
  await app.server.go('general');
  await expect(app.server.write).toHaveValue('');
  await app.rail.go('home');
  await app.server.open();
  await app.server.go('Packing');
  await expect(app.server.write).toHaveValue('Bring the');
});

test('a post is put among the things to do, and one deleted comes back with Undo', async ({signedIn: app}) => {
  await app.server.post('Print the map');
  await app.server.of(app.server.post_('Print the map'));
  await app.server.line('To do').click();
  const task = app.server.toDo.locator('.task', {hasText: 'Print the map'});
  await expect(task).toBeVisible();
  await task.locator('.task-box').click();
  await expect(task.locator('.task-box')).toHaveAttribute('aria-pressed', 'true');

  await app.server.of(app.server.post_('Print the map'));
  await app.server.line('Delete').click();
  await expect(app.server.post_('Print the map')).toBeHidden();
  await app.page.keyboard.press('Control+z');
  await expect(app.server.post_('Print the map')).toBeVisible();
});

test('someone asked in is in once they accept; then what each writes, and what is to do, is the other’s too', async ({signedIn: app, another}) => {
  const bo = await addBo(app, another);
  await bo.server.open();
  await expect(bo.server.name).toHaveText('Trip');
  await bo.rail.go('home');

  await app.server.go('general');
  await app.server.post('The gate is open.');
  await bo.comeBack();
  await expect(bo.rail.button('server'), 'marked on the tab while it is not read').toHaveAccessibleDescription(/\S/);
  await bo.server.open();
  await expect(bo.server.post_('The gate is open.')).toBeVisible();
  await expect(bo.rail.button('server')).toHaveAccessibleDescription('');

  await bo.server.toDo.locator('.task-next .task-title').fill('Close it at six');
  await bo.page.keyboard.press('Enter');
  await expect(async () => {
    await app.comeBack();
    await expect(app.server.toDo).toContainText('Close it at six', {timeout: 1000});
  }).toPass();
});

test('what is new in another thread is said beside the talk, and leads there', async ({signedIn: app, another}) => {
  await app.server.makeThread('Gates');
  const bo = await addBo(app, another);
  await app.server.go('general');
  await bo.server.open();
  await bo.server.go('Gates');
  await bo.server.post('West one is stuck.');
  await app.comeBack();
  const slip = app.server.beside.getByRole('button', {name: /Gates/});
  await expect(slip).toContainText('1 new');
  await expect(slip).toContainText('West one is stuck.');
  await slip.click();
  await expect(app.server.head).toHaveText('Gates');
  await expect(app.server.post_('West one is stuck.')).toBeVisible();
});

test('a server is renamed where its name stands; deleted, it is brought back; another is chosen from the name', async ({signedIn: app}) => {
  await app.server.name.click();
  await app.server.line('Rename').click();
  const field = app.main.locator('.place-index .name-in');
  await field.fill('Voyage');
  await field.press('Enter');
  await expect(app.server.name).toHaveText('Voyage');

  await app.server.make('港');
  await app.server.choose('Voyage');
  await app.server.members();
  await app.main.getByRole('button', {name: 'Delete', exact: true}).click();
  await app.main.getByRole('button', {name: 'Undo'}).click();
  await expect(app.server.name).toHaveText('Voyage');
  await app.server.choose('港');
});

test('making a server is left with Escape, back at the thread one was in', async ({signedIn: app}) => {
  await app.server.name.click();
  await app.server.line('New server…').click();
  await expect(app.server.head.locator('.name-in')).toBeFocused();
  await app.page.keyboard.press('Escape');
  await expect(app.server.head).toHaveText('general');
});

test('leaving says first what comes of it', async ({signedIn: app}) => {
  await app.server.members();
  const leave = app.main.getByRole('button', {name: 'Leave', exact: true});
  await leave.click();
  await expect(app.server.slip).toContainText('No one else is in it, so it is deleted.');
  await app.server.slip.getByRole('button', {name: 'Cancel'}).click();
  await expect(app.server.slip).toBeHidden();
  await expect(leave).toBeFocused();
});

test('a message not sent keeps its words, says so once, and goes when tried again', async ({signedIn: app}) => {
  await app.page.route('**/v1/boards/*/posts', (r) => r.request().method() === 'POST' ? r.abort() : r.continue());
  await app.server.write.fill('Is anyone there?');
  await app.server.write.press('Control+Enter');
  const failed = app.main.getByRole('alert').filter({hasText: 'Not sent.'});
  await expect(failed).toBeVisible();
  await expect(app.server.write).toHaveValue('Is anyone there?');
  await app.page.unroute('**/v1/boards/*/posts');
  await failed.getByRole('button', {name: 'Try again'}).click();
  await expect(app.server.post_('Is anyone there?')).toBeVisible();
  await expect(app.server.write).toHaveValue('');
  await expect(failed).toBeHidden();
});
