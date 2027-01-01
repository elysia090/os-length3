import assert from 'node:assert/strict';
import {test} from 'node:test';
import {PLACE_PAGES, placeName, placeStep, restorePlace} from './places.ts';

test('the tabs in their order, and the place beside each', () => {
  assert.deepEqual(PLACE_PAGES.map(placeName), ['Home', 'Forge', 'Git', 'Server', 'Inbox', 'Runtime']);
  assert.equal(placeStep('home', 1), 'forge');
  assert.equal(placeStep('home', -1), null);
  assert.equal(placeStep('runtime', 1), null);
  assert.equal(placeStep('git', -1), 'forge');
  assert.equal(placeStep('remote', 1), null);
});

test('a stored place is validated and falls back to Home', () => {
  assert.equal(restorePlace('inbox'), 'inbox');
  assert.equal(restorePlace('remote'), 'remote');
  for (const no of ['new-repo', 'file', 'settings', null, 3, '__proto__', 'toString']) assert.equal(restorePlace(no), 'home');
});
