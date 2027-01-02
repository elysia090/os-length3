import {expect, test} from './fixtures.ts';

// Paying, as a person does it on the Remote with the plan (global-setup.ts: WHY_PLAN=1, its Stripe the
// stand-in in test mode): a tier chosen on the Plan, Stripe's Checkout with Stripe's test cards (4242 pays,
// 0002 is declined, 3155 asks for 3-D Secure first), and the portal, where the tier is changed and the
// subscription cancelled and kept; each time back on the Plan, which says once how it went. Each test's person
// is signed in already (fixtures.ts, planSignedIn) and goes from Home to Remote, where the Plan is.

test('a tier paid for with 4242 in Checkout is the plan shown as yours after, its use against what it keeps', async ({planSignedIn: app}) => {
  await app.remote.open('Plan');
  await expect(app.remote.plan).toContainText('Free plan');
  // What is bought is said first, where it stands: what it costs, how it is billed and ends. Called off, it is as it was.
  const pro = app.remote.tier('Pro Plan');
  await pro.getByRole('button', {name: 'Subscribe'}).click();
  await expect(pro).toContainText('$14 / month');
  await expect(pro).toContainText('Renews automatically until cancelled');
  await pro.getByRole('button', {name: 'Cancel'}).click();
  await expect(pro.getByRole('button', {name: 'Subscribe'})).toBeFocused();
  await app.remote.subscribe('Pro Plan');

  // Stripe's Checkout, in test mode: the tier and what it keeps at the left, the card at the right.
  await expect(app.page.getByText('Test mode', {exact: true})).toBeVisible();
  await expect(app.page.getByText('256 GB on the Remote')).toBeVisible();
  await app.stripe.pay('4242 4242 4242 4242');

  await app.settled();
  await expect(app.remote.told).toHaveText('Payment successful: you are now on Pro.');
  await expect(app.remote.on).toHaveText('Pro Plan');
  await expect(app.remote.plan.getByText('Remote storage used')).toBeVisible();
  await expect(app.remote.plan).toContainText('of 256 GB');
  await app.rail.go('home');
  await app.remote.open('Plan');
  await expect(app.remote.on).toHaveText('Pro Plan');
});

test('a card that is declined is said under it in Checkout and nothing is sent; Back says nothing was charged', async ({planSignedIn: app}) => {
  await app.remote.subscribe('Go Plan');
  await app.stripe.pay('4000 0000 0000 0002');
  await expect(app.stripe.cardSays).toHaveText('Your card was declined.');
  await expect(app.stripe.number).toHaveAttribute('aria-invalid', 'true');
  // What is wrong before it is tried is said there too, without asking anyone.
  await app.stripe.number.fill('4242 4242 4242 4241');
  await app.page.getByRole('button', {name: 'Subscribe'}).click();
  await expect(app.stripe.cardSays).toHaveText('Your card number is invalid.');

  await app.page.getByRole('link', {name: 'Back to why'}).click();
  await app.settled();
  await expect(app.remote.told).toHaveText('Payment cancelled: no charge applied and plan remains unchanged.');
  // Free as it was: its own card current, nothing said again beside the plans.
  await expect(app.remote.on).toHaveText('Free plan');
});

test('3-D Secure with 3155: Fail goes back to Checkout and says so with nothing paid; Complete pays', async ({planSignedIn: app}) => {
  await app.remote.subscribe('Max Plan');
  await app.stripe.pay('4000 0025 0000 3155');
  await app.stripe.secure('Fail');
  await expect(app.stripe.cardSays).toHaveText('We are unable to authenticate your payment method. Please choose a different payment method and try again.');
  await expect(app.page.getByText('Subscribe to Max', {exact: true})).toBeVisible();

  await app.stripe.pay('4000 0025 0000 3155');
  await app.stripe.secure('Complete');
  await app.settled();
  await expect(app.remote.told).toHaveText('Payment successful: you are now on Max.');
  await expect(app.remote.on).toHaveText('Max Plan');
});

test('a tier changed from the Plan is confirmed in Stripe\'s portal, and the Plan says the new one once back', async ({planSignedIn: app}) => {
  await app.remote.subscribe('Go Plan');
  await app.stripe.pay('4242 4242 4242 4242');
  await expect(app.remote.on).toHaveText('Go Plan');

  // Up: the portal at the step that changes it, what it costs now, Confirm, and back.
  await app.remote.tier('Pro Plan').getByRole('button', {name: 'Upgrade'}).click();
  await expect(app.page.getByRole('heading', {name: 'Confirm your updated plan'})).toBeVisible();
  await expect(app.page.getByText('Amount due today', {exact: true})).toBeVisible();
  await app.page.getByRole('button', {name: 'Confirm'}).click();
  await app.settled();
  await expect(app.remote.told).toHaveText('You are now on Pro.');
  await expect(app.remote.on).toHaveText('Pro Plan');

  // Down again from the portal's own list, under Manage plan.
  await app.remote.room.getByRole('button', {name: 'Manage plan'}).click();
  await expect(app.stripe.subscription).toContainText('Pro');
  await app.page.getByRole('link', {name: 'Update subscription'}).click();
  await app.page.getByRole('link', {name: 'Select Go'}).click();
  await expect(app.page.getByText('Credited to your next invoice', {exact: true})).toBeVisible();
  await app.page.getByRole('button', {name: 'Confirm'}).click();
  await expect(app.page.getByRole('status')).toHaveText('Your subscription has been updated.');
  await expect(app.page.getByRole('table')).toContainText('Go → Pro');
  await app.page.getByRole('link', {name: 'Return to why'}).click();
  await app.settled();
  await expect(app.remote.told).toHaveText('You are now on Go.');
  await expect(app.remote.on).toHaveText('Go Plan');
});

test('cancelled in the portal, it stays to the period\'s end and the Plan says until when; Renew plan keeps it', async ({planSignedIn: app}) => {
  await app.remote.subscribe('Pro Plan');
  await app.stripe.pay('4242 4242 4242 4242');
  await expect(app.remote.on).toHaveText('Pro Plan');

  await app.remote.room.getByRole('button', {name: 'Manage plan'}).click();
  await app.page.getByRole('link', {name: 'Cancel subscription'}).click();
  await app.page.getByRole('button', {name: 'Cancel plan'}).click();
  await expect(app.stripe.subscription).toContainText('Your subscription will be canceled on');
  await app.page.getByRole('link', {name: 'Return to why'}).click();
  await app.settled();
  await expect(app.remote.told).toHaveText(/^Subscription cancelled: Pro remains active until .+; no further charges\.$/);
  await expect(app.remote.plan).toContainText(/Expires on /);
  // Still Pro until then.
  await expect(app.remote.on).toHaveText('Pro Plan');

  await app.remote.room.getByRole('button', {name: 'Manage plan'}).click();
  await app.page.getByRole('button', {name: 'Renew plan'}).click();
  await expect(app.stripe.subscription).toContainText('Your plan renews on');
  await app.page.getByRole('link', {name: 'Return to why'}).click();
  await app.settled();
  await expect(app.remote.told).toHaveText(/^Pro active: renews on /);
  await expect(app.remote.plan).toContainText(/Renews /);
});
