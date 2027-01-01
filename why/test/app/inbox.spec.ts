import {expect, test} from './fixtures.ts';

// Inbox: what was said to one person, kept on the Remote. Who writes for the first time asks first; what has come and is
// not read is marked on the tab and on the line of who sent it; what is half written stays with its conversation.

test('a first message asks; accepted, both talk, and what is not read is marked until it is', async ({signedIn: app, another}) => {
  const bo = await another('Bo');
  await bo.inbox.named();
  await app.inbox.writeTo(bo.handle, 'The west gate was open. Shall we note it?');
  await expect(app.inbox.head).toContainText(/Bo|bo-/);

  await bo.comeBack();
  await bo.inbox.conversation(app.person).click();
  await expect(bo.inbox.index).toContainText(`${app.person} asks to write`);
  await expect(bo.inbox.letters).toContainText('The west gate was open.');
  await expect(bo.inbox.message, 'not answered before it is accepted').toHaveCount(0);
  await bo.main.getByRole('button', {name: 'Accept'}).click();
  await bo.inbox.send('Yes, both times.');

  await app.rail.go('home');
  await app.comeBack();
  await expect(app.rail.button('inbox')).toHaveAccessibleDescription(/\S/);
  await app.rail.go('inbox');
  await expect(app.inbox.letters).toContainText('Yes, both times.');
  await expect(app.rail.button('inbox')).toHaveAccessibleDescription('');
});

test('a message half written stays with its conversation', async ({signedIn: app, another}) => {
  const bo = await another('Bo'), cy = await another('Cy');
  await bo.inbox.named();
  await cy.inbox.named();
  await app.inbox.writeTo(bo.handle, 'Hello');
  await app.inbox.writeTo(cy.handle, 'Hello too');
  await app.inbox.message.fill('Half a thought');
  await app.inbox.conversation(bo.person).click();
  await expect(app.inbox.message).toHaveValue('');
  await app.rail.go('home');
  await app.rail.go('inbox');
  await app.inbox.conversation(cy.person).click();
  await expect(app.inbox.message).toHaveValue('Half a thought');
});

test('a name no one has is said where it is written, which stays; Escape leaves with nothing begun', async ({signedIn: app}) => {
  await app.inbox.named();
  await app.inbox.newMessage.click();
  await app.inbox.recipient.fill('nobody-of-this-name');
  await app.inbox.recipient.press('Enter');
  await expect(app.main.getByRole('alert').filter({hasText: 'No user found with that name'})).toBeVisible();
  await expect(app.inbox.recipient).toHaveText('nobody-of-this-name');
  await app.inbox.recipient.press('Escape');
  await expect(app.inbox.recipient).toBeHidden();
  await expect(app.inbox.newMessage).toBeFocused();
  // With no one yet, one's own name stands there, for others to write to.
  await expect(app.main.getByText('People write to you by this name.')).toBeVisible();
});

test('someone blocked goes from the list at once, and comes back with Undo', async ({signedIn: app, another}) => {
  const bo = await another('Bo');
  await bo.inbox.named();
  await app.inbox.writeTo(bo.handle, 'Hello');
  await app.inbox.of(app.inbox.conversation(bo.person));
  await app.inbox.line('Block').click();
  await expect(app.inbox.index.getByText('Blocked')).toBeVisible();
  await app.inbox.index.getByRole('button', {name: 'Undo'}).click();
  await expect(app.inbox.conversation(bo.person)).toBeVisible();
});

test('signed out, the way in is there and nothing else; coming in through it comes back to the Inbox', async ({app}) => {
  await app.rail.go('inbox');
  await expect(app.main.getByText('Signed in, you have a name others can write to.')).toBeVisible();
  await expect(app.inbox.newMessage).toBeHidden();
  await app.main.getByRole('button', {name: 'Continue with Development'}).click();
  await app.atProvider('Ada Inbox');
  await app.settled();
  await expect(app.page.locator('#page')).toHaveAttribute('data-place', 'inbox');
  await expect(app.inbox.newMessage).toBeVisible();
});
