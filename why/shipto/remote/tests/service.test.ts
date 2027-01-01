import assert from 'node:assert/strict';
import {test} from 'node:test';
import {sql} from 'drizzle-orm';
import {createApp, sha256} from '../serve/app.ts';
import {createAuth} from '../people/auth.ts';
import {memoryBucket} from '../bytes/bucket.ts';
import * as schema from '../db/schema.ts';
import type {Db} from '../serve/request.ts';
import {sweep} from '../repos/sweep.ts';
import {accept, APP, BASE, bearerOf, count, enc, freshDb as fresh, idOf, named, released, SECRET, service, sessionOf, upload, type Service} from './testing.ts';
import homeSync from '../../../home/home-sync.json' with {type: 'json'};
import desktopPins from '../../desktop-releases.json' with {type: 'json'};

/** Who a session is, as the Remote says (the name the app's off ask shows comes from here). */
const whoIs = async (s: Service, token: string) =>
  (await s.call('GET', '/api/auth/get-session', {token})).json as unknown as {user: {id: string; name: string}; session: {id: string; token: string}};
/** A passkey sign-in `ago` ms before now made this session, as auth.ts records one (no authenticator in a test). */
async function prove(s: Service, token: string, ago = 0) {
  const {user, session} = await whoIs(s, token);
  const proof = {proofSession: session.id, proofAt: new Date(Date.now() - ago)};
  await s.db.insert(schema.guard).values({userId: user.id, ...proof}).onConflictDoUpdate({target: schema.guard.userId, set: proof});
}
/** The sessions of the account `token` is in, as Remote → Devices lists them. */
const sessionsOf = async (s: Service, token: string) =>
  (await s.call('GET', '/api/auth/list-sessions', {token})).json as unknown as {id: string; token: string}[];

test('nothing of the work is answered without a session', async () => {
  const s = await service();
  assert.equal((await s.call('GET', '/v1/repos')).status, 401);
  assert.equal((await s.call('GET', '/v1/repos', {token: 'not-a-session'})).status, 401);
  const t = await s.start();
  assert.deepEqual((await s.call('GET', '/v1/repos', {token: t})).json, []);
});

test('an account is a provider identity: the same person signs in to the same account', async () => {
  const s = await service();
  const a = await s.start('Ren'), b = await s.start('Ren'), other = await s.start('Mio');
  const who = async (t: string) => ((await s.call('GET', '/api/auth/get-session', {token: t})).json as unknown as {user: {id: string; name: string}}).user;
  assert.equal((await who(a)).id, (await who(b)).id);
  assert.notEqual((await who(a)).id, (await who(other)).id);
  assert.equal((await who(a)).name, 'Ren');
  // The session's own token as the database keeps it (and get-session says it) is no bearer by itself: only signed,
  // as its cookie holds it. A copy of the database opens no session. And a page is handed no bearer, ever.
  const asked = await s.call('GET', '/api/auth/get-session', {token: a});
  const raw = (asked.json as unknown as {session: {token: string}}).session.token;
  assert.equal((await s.call('GET', '/v1/repos', {token: raw})).status, 401);
  assert.equal(asked.headers.get('set-auth-token'), null);
  assert.match(a, new RegExp(`^${raw}\\.[A-Za-z0-9+/]+=*$`));
  assert.equal((await s.call('GET', '/v1/repos', {token: a})).status, 200);
  // Signed by anything but the Remote's secret, it is no one.
  assert.equal((await s.call('GET', '/v1/repos', {token: `${raw}.${btoa('x'.repeat(32))}`})).status, 401);
  // No way in without a provider: there are no blank accounts.
  assert.notEqual((await s.call('POST', '/api/auth/sign-in/anonymous', {body: {}})).status, 200);
  assert.deepEqual((await s.call('GET', '/v1/about')).json, {passkey: true, providers: ['dev'], domain: 'length3.test', app: APP});
});

test('a device asks for a code, a signed-in browser approves it, the device gets its own session', async () => {
  const s = await service();
  const t = await s.start();
  const asked = await s.call('POST', '/api/auth/device/code', {body: {client_id: 'why'}});
  assert.equal(asked.status, 200, JSON.stringify(asked.json));
  const {device_code, user_code, verification_uri_complete} = asked.json as unknown as {device_code: string; user_code: string; verification_uri_complete: string};
  assert.ok(verification_uri_complete.startsWith(`${APP}/?device`));
  // On the origin the Remote says its app is on, by whatever name a device reaches it (why/shipto/login.rs device_page_ok).
  assert.ok(verification_uri_complete.startsWith(`${(await s.call('GET', '/v1/about')).json.app}/?device`));
  const poll = () => s.call('POST', '/api/auth/device/token', {body: {grant_type: 'urn:ietf:params:oauth:grant-type:device_code', device_code, client_id: 'why'}});
  assert.equal((await poll()).json.error, 'authorization_pending');
  // Unknown clients cannot ask.
  assert.notEqual((await s.call('POST', '/api/auth/device/code', {body: {client_id: 'someone-else'}})).status, 200);
  // The browser first claims the code it was shown (the page asks which device), then approves.
  const claimed = await s.call('GET', `/api/auth/device?user_code=${encodeURIComponent(user_code)}`, {token: t});
  assert.equal(claimed.status, 200, JSON.stringify(claimed.json));
  const approved = await s.call('POST', '/api/auth/device/approve', {token: t, body: {userCode: user_code}});
  assert.equal(approved.status, 200, JSON.stringify(approved.json));
  // Polling sooner than the interval says so; after it, the token comes (its last poll moved back past the interval, not waited out).
  await s.db.execute(sql`update device_code set last_polled_at = last_polled_at - interval '6 seconds'`);
  const got = await poll();
  assert.equal(got.status, 200, JSON.stringify(got.json));
  const deviceToken = got.json.access_token as string;
  assert.ok(deviceToken && deviceToken !== t);
  assert.deepEqual((await s.call('GET', '/v1/repos', {token: deviceToken})).json, []);
  // Each is a session of its own, listed together, and ended one by one.
  const list = await s.call('GET', '/api/auth/list-sessions', {token: t});
  assert.equal((list.json as unknown[]).length, 2);
});

test('what would let someone in for good, or shut the person out, asks for a sign-in just now: a token taken from a device does none of it', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const held: [string, string, unknown?][] = [['GET', '/api/auth/passkey/generate-register-options'], ['POST', '/api/auth/device/approve', {userCode: 'ABCDEFGH'}],
    ['POST', '/api/auth/link-social', {provider: 'dev', callbackURL: APP}], ['POST', '/api/auth/unlink-account', {providerId: 'dev'}],
    ['POST', '/api/auth/passkey/delete-passkey', {id: 'none'}]];
  const confirm = async (token: string) => { for (const [m, p, body] of held) { const r = await s.call(m, p, {token, body}); assert.deepEqual([r.status, r.json.confirm], [403, true], p); } };
  // Signed in with the provider just now: a passkey may be made.
  assert.equal((await s.call('GET', '/api/auth/passkey/generate-register-options', {token: t})).status, 200);
  // Five minutes on, each is refused, saying to confirm it is them.
  const me = await idOf(s, t);
  await s.db.update(schema.guard).set({signedAt: new Date(Date.now() - 6 * 60_000)}).where(sql`user_id = ${me}`);
  await confirm(t);
  // A passkey's sign-in just now, by this very session, confirms it.
  await s.db.update(schema.guard).set({proofSession: await sessionOf(s, t), proofAt: new Date()}).where(sql`user_id = ${me}`);
  assert.equal((await s.call('GET', '/api/auth/passkey/generate-register-options', {token: t})).status, 200);
  // A device's own session (the device flow's: never a sign-in) does none of it, however new.
  const asked = (await s.call('POST', '/api/auth/device/code', {body: {client_id: 'why'}})).json as unknown as {device_code: string; user_code: string};
  await s.call('GET', `/api/auth/device?user_code=${encodeURIComponent(asked.user_code)}`, {token: t});
  assert.equal((await s.call('POST', '/api/auth/device/approve', {token: t, body: {userCode: asked.user_code}})).status, 200);
  const device = (await s.call('POST', '/api/auth/device/token', {body: {grant_type: 'urn:ietf:params:oauth:grant-type:device_code', device_code: asked.device_code, client_id: 'why'}})).json.access_token as string;
  assert.ok(device);
  await confirm(device);
});

test('Devices: a session signed in days ago still lists the devices (Better Auth would ask for a fresh one)', async () => {
  const s = await service();
  const a = await s.start('Ren'), b = await s.start('Ren');
  const raw = (t: string) => t.split('.')[0]; // the bearer is the session's token and its signature
  await s.db.execute(sql`update session set created_at = now() - interval '3 days'`);
  const got = await s.call('GET', '/api/auth/list-sessions', {token: a});
  assert.equal(got.status, 200, JSON.stringify(got.json));
  // The session asking is told its own token; another is named by its id, never its token.
  const ids = ((await s.db.execute(sql`select id, token from session`)).rows as {id: string; token: string}[]);
  const idOfToken = (t: string) => ids.find((x) => x.token === raw(t))!.id;
  assert.deepEqual((got.json as unknown as {token: string}[]).map((x) => x.token).sort(), [raw(a), `id:${idOfToken(b)}`].sort());
  assert.equal((await s.call('GET', '/api/auth/list-sessions')).status, 401);
  // An ended session is not listed.
  // Better Auth keeps its moments without a zone, as UTC (as the sweep reads them).
  await s.db.execute(sql`update session set expires_at = now() at time zone 'utc' - interval '1 second' where token = ${raw(b)}`);
  assert.deepEqual((await sessionsOf(s, a)).map((x) => x.token), [raw(a)]);
});

test('Devices: another device is signed out from any of the account\'s, and from no one else\'s', async () => {
  const s = await service();
  const laptop = await s.start('Ren'), phone = await s.start('Ren'), mio = await s.start('Mio');
  const phoneId = (await whoIs(s, phone)).session.id;
  const phoneRow = (await sessionsOf(s, laptop)).find((d) => d.id === phoneId);
  assert.ok(phoneRow, 'the other device is listed');
  // Another account cannot end it, even holding the row's token: it is not that account's session.
  await s.call('POST', '/api/auth/revoke-session', {token: mio, body: {token: phoneRow.token}});
  assert.equal((await s.call('GET', '/v1/repos', {token: phone})).status, 200);
  // The same call why makes (`why remote devices rm N`) and the row's Sign out makes: the phone is out, the laptop stays.
  assert.equal((await s.call('POST', '/api/auth/revoke-session', {token: laptop, body: {token: phoneRow.token}})).status, 200);
  assert.equal((await s.call('GET', '/v1/repos', {token: phone})).status, 401);
  assert.equal((await s.call('GET', '/v1/repos', {token: laptop})).status, 200);
  assert.deepEqual((await sessionsOf(s, laptop)).map((d) => d.id), [(await whoIs(s, laptop)).session.id]);
});

test('SSH: a device says it listens, and to whom, but never where; any of the account\'s pages may stop it, a page never starts one, and no one else sees or stops it', async () => {
  const s = await service();
  const laptop = await s.start('Ren'), web = await s.start('Ren'), mio = await s.start('Mio');
  // As why and the app's core call: the bearer, and no Origin (a browser always sends one).
  const device = async (method: string, path: string, token: string, body?: unknown) => {
    const r = await s.app.request(`${BASE}${path}`, {method, headers: {Authorization: `Bearer ${token}`, ...(body === undefined ? {} : {'Content-Type': 'application/json'})},
      body: body === undefined ? undefined : JSON.stringify(body)});
    return {status: r.status, json: await r.json() as Record<string, unknown>};
  };
  type Row = {device: string; agent: string; scope: string; current: boolean; since: number; seen: number};
  const listed = async (token: string) => (await s.call('GET', '/v1/ssh', {token})).json as unknown as Row[];
  assert.deepEqual(await listed(laptop), []);
  assert.equal((await device('PUT', '/v1/ssh/this', laptop, {scope: 'device'})).status, 200);
  const {session: {id: laptopId}, user: {id: laptopUser}} = await whoIs(s, laptop);
  // Each of the account's sessions sees that it listens, to whom, since when, and which is its own: nothing more.
  const seen = await listed(web);
  assert.deepEqual(seen.map((r) => [r.device, r.scope, r.current]), [[laptopId, 'device', false]]);
  assert.deepEqual(Object.keys(seen[0]).sort(), ['agent', 'current', 'device', 'scope', 'seen', 'since']);
  assert.ok(seen[0].since > 0 && seen[0].seen >= seen[0].since);
  assert.equal((await listed(laptop))[0].current, true);
  // An older why still sends where it is reached: none of it is kept, and none of it is ever answered.
  const old = {port: 22000, destinations: ['ssh -p 22000 notes@192.168.1.5', 'ssh -p 22000 trip@192.168.1.5']};
  assert.equal((await device('PUT', '/v1/ssh/this', laptop, old)).status, 200);
  assert.equal((await device('POST', '/v1/ssh/this/beat', laptop, {destinations: old.destinations})).json.on, true);
  // Compare the response and stored row structurally. A legitimate timestamp
  // or generated ID can coincidentally contain the digits of the old port.
  const afterLegacy = await listed(web);
  assert.deepEqual(afterLegacy.map(({since: _since, seen: _seen, ...row}) => row),
    [{device: laptopId, agent: seen[0].agent, scope: 'device', current: false}]);
  assert.ok(afterLegacy[0].since > 0 && afterLegacy[0].seen >= afterLegacy[0].since);
  const kept = (await s.db.execute(sql`select * from ssh`)).rows;
  assert.deepEqual(kept.map(({since, seen_at, ...row}) => row),
    [{session_id: laptopId, user_id: laptopUser, scope: 'device'}]);
  // To whom it listens changes with what the device says at its beat; a word that is not one is refused.
  assert.equal((await device('POST', '/v1/ssh/this/beat', laptop, {scope: 'network'})).json.on, true);
  assert.deepEqual((await listed(web)).map((r) => r.scope), ['network']);
  for (const bad of [{scope: 'everyone'}, {scope: '0.0.0.0'}, {scope: 1}]) {
    assert.equal((await device('PUT', '/v1/ssh/this', laptop, bad)).status, 400, JSON.stringify(bad));
    assert.equal((await device('POST', '/v1/ssh/this/beat', laptop, bad)).status, 400, JSON.stringify(bad));
  }
  // Another account sees none of it and cannot stop it.
  assert.deepEqual(await listed(mio), []);
  assert.equal((await s.call('POST', `/v1/ssh/${laptopId}/off`, {token: mio})).status, 404);
  assert.equal((await device('POST', '/v1/ssh/this/beat', laptop, {})).json.on, true);
  // A page cannot turn SSH on, for itself or anyone: only the device, as itself.
  const fromPage = await s.call('PUT', '/v1/ssh/this', {token: web, body: {scope: 'device'}});
  assert.deepEqual([fromPage.status, fromPage.json.error], [403, 'SSH must be enabled on the physical device']);
  assert.equal((await s.call('POST', `/v1/ssh/${laptopId}/on`, {token: web})).status, 404);
  assert.equal((await listed(web)).length, 1);
  // The web turns it off; the device's next beat hears so, and a beat never turns it on again.
  const off = await s.call('POST', `/v1/ssh/${laptopId}/off`, {token: web});
  assert.deepEqual([off.status, off.json.on], [200, false]);
  assert.equal((await device('POST', '/v1/ssh/this/beat', laptop, {scope: 'device'})).json.on, false);
  assert.deepEqual(await listed(web), []);
  assert.equal((await s.call('POST', `/v1/ssh/${laptopId}/off`, {token: web})).status, 404);
  // On again at the device (no scope said: this device only), then off from the device itself; signing the device out takes it too.
  await device('PUT', '/v1/ssh/this', laptop, {});
  assert.deepEqual((await listed(web)).map((r) => r.scope), ['device']);
  assert.deepEqual((await device('DELETE', '/v1/ssh/this', laptop)).json, {on: false, changed: true});
  await device('PUT', '/v1/ssh/this', laptop, {scope: 'network'});
  const row = (await sessionsOf(s, web)).find((d) => d.id === laptopId)!;
  assert.equal((await s.call('POST', '/api/auth/revoke-session', {token: web, body: {token: row.token}})).status, 200);
  assert.deepEqual(await listed(web), []);
  assert.equal((await device('POST', '/v1/ssh/this/beat', laptop, {})).status, 401);
});

test('Turning off is confirmed by a passkey for five minutes and no longer, and the repo\'s name written out', async () => {
  const s = await service();
  const t = await s.start('Ren');
  for (const r of ['notes', 'trip']) await s.call('PATCH', `/v1/repos/${r}/draft`, {token: t, body: {version: 0, set: {}, remove: []}});
  const off = (repo: string, typed = repo) => s.call('POST', `/v1/repos/${repo}/off`, {token: t, body: {repo: typed}});
  // Without a passkey just now, nothing; with one, the name must be the repo's own, as it is written.
  const none = await off('notes');
  assert.deepEqual([none.status, none.json.error], [403, 'Authenticate with passkey.']);
  await prove(s, t, 4 * 60 * 1000);
  for (const typed of ['Notes', ' notes', 'trip']) {
    const wrong = await off('notes', typed);
    assert.deepEqual([wrong.status, wrong.json.error], [403, 'Name does not match.'], typed);
  }
  assert.equal((await off('notes')).status, 200);
  // Past five minutes the passkey is asked again.
  await prove(s, t, 5 * 60 * 1000 + 1000);
  const late = await off('trip');
  assert.deepEqual([late.status, late.json.error], [403, 'Authenticate with passkey.']);
  // A proof is one session's: another device of the same account is not confirmed by it.
  await prove(s, t);
  const other = await s.start('Ren');
  assert.equal((await s.call('POST', '/v1/repos/trip/off', {token: other, body: {repo: 'trip'}})).status, 403);
  // There is no code to set any more.
  assert.equal((await s.call('POST', '/v1/off-code', {token: t, body: {code: 'AB12C'}})).status, 404);
});

test('a draft changes only from the version it was read at; a cut records it', async () => {
  const s = await service();
  const t = await s.start();
  const put = async (text: string) => {
    const bytes = enc.encode(text);
    const sha = await sha256(bytes);
    assert.equal((await s.call('PUT', `/v1/blobs/${sha}`, {token: t, bytes})).status, 201);
    return sha;
  };
  const readme = await put('# notes\n');
  // A diff naming a blob not there yet says which.
  const ghost = await sha256(enc.encode('not uploaded'));
  assert.deepEqual((await s.call('PATCH', '/v1/repos/notes/draft', {token: t, body: {version: 0, set: {'a.md': ghost}, remove: []}})).json, {missing: [ghost]});
  const v1 = await s.call('PATCH', '/v1/repos/notes/draft', {token: t, body: {version: 0, set: {'README.md': readme, docs: null}, remove: []}});
  assert.deepEqual(v1.json, {version: 1});
  // Two devices on version 1: one lands, the other gets the draft to merge.
  const plan = await put('plan\n');
  assert.equal((await s.call('PATCH', '/v1/repos/notes/draft', {token: t, body: {version: 1, set: {'docs/plan.md': plan}, remove: ['docs']}})).json.version, 2);
  const stale = await s.call('PATCH', '/v1/repos/notes/draft', {token: t, body: {version: 1, set: {'x.md': plan}, remove: []}});
  assert.equal(stale.status, 409);
  assert.deepEqual(stale.json, {version: 2});
  // Paths that leave the repo or touch .git never get in.
  for (const p of ['../x', '.git/config', 'a//b', 'src/.GIT./hooks']) {
    assert.equal((await s.call('PATCH', '/v1/repos/notes/draft', {token: t, body: {version: 2, set: {[p]: null}, remove: []}})).status, 400, p);
  }
  // Commit: the draft as it is at version 2.
  const first = await s.call('POST', '/v1/repos/notes/cuts', {token: t, body: {version: 2, parent: null, kind: 'Fix', title: '最初', issue: 'issue/001.md', note: '', added: 2, removed: 0}});
  assert.equal(first.status, 201);
  const id = first.json.id as string;
  const one = await s.call('GET', `/v1/repos/notes/cuts/${id}`, {token: t});
  assert.deepEqual([one.json.tree, one.json.added, one.json.title, 'userId' in one.json], [{'README.md': readme, 'docs/plan.md': plan}, 2, '最初', false]);
  // A cut from an older version, or an older parent, is refused with what is there.
  assert.deepEqual((await s.call('POST', '/v1/repos/notes/cuts', {token: t, body: {version: 1, parent: id, title: 'x'}})).json, {head: id, version: 2});
  assert.equal((await s.call('POST', '/v1/repos/notes/cuts', {token: t, body: {version: 2, parent: null, title: 'x'}})).status, 409);
  const repos = await s.call('GET', '/v1/repos', {token: t});
  assert.deepEqual((repos.json as unknown as {name: string; head: string; version: number; bytes: number}[]).map((r) => [r.name, r.head, r.version, r.bytes]), [['notes', id, 2, 13]]);
  const log = await s.call('GET', '/v1/repos/notes/log', {token: t});
  assert.deepEqual((log.json as unknown as {id: string; title: string; tree: object}[]).map((c) => [c.id, c.title]), [[id, '最初']]);
  // Turning a repo off asks for a passkey just now and the repo's name; it then answers only that it is off.
  const off = (body: unknown) => s.call('POST', '/v1/repos/notes/off', {token: t, body});
  assert.equal((await off({repo: 'notes'})).status, 403); // no passkey yet
  const session = ((await s.call('GET', '/api/auth/get-session', {token: t})).json as unknown as {session: {id: string}; user: {id: string}});
  await s.db.insert(schema.guard).values({userId: session.user.id, proofSession: session.session.id, proofAt: new Date()})
    .onConflictDoUpdate({target: schema.guard.userId, set: {proofSession: session.session.id, proofAt: new Date()}});
  assert.equal((await off({repo: 'other'})).status, 403);
  assert.equal((await off({repo: 'notes'})).status, 200);
  assert.equal((await s.call('GET', `/v1/repos/notes/cuts/${id}`, {token: t})).status, 410);
  assert.equal((await s.call('PATCH', '/v1/repos/notes/draft', {token: t, body: {version: 2, set: {}, remove: []}})).status, 410);
  const listed = (await s.call('GET', '/v1/repos', {token: t})).json as unknown as {name: string; offAt: number; until: number}[];
  assert.equal(listed[0].name, 'notes');
  assert.ok(listed[0].offAt && listed[0].until - listed[0].offAt === 30 * 24 * 3600 * 1000);
  // On: back at once, history and all.
  assert.equal((await s.call('POST', '/v1/repos/notes/on', {token: t})).status, 200);
  assert.equal((await s.call('GET', `/v1/repos/notes/cuts/${id}`, {token: t})).status, 200);
  // Thirty days on, it goes for good.
  await s.db.update(schema.repo).set({offAt: new Date(Date.now() - 31 * 24 * 3600 * 1000)});
  await sweep(s.db, s.bucket);
  assert.deepEqual((await s.call('GET', '/v1/repos', {token: t})).json, []);
  assert.equal((await s.call('GET', `/v1/repos/notes/cuts/${id}`, {token: t})).status, 404);
});

test('an account sees only its own: blobs, repos, settings', async () => {
  const s = await service();
  const a = await s.start('A'), b = await s.start('B');
  const bytes = enc.encode('mine');
  const sha = await sha256(bytes);
  await s.call('PUT', `/v1/blobs/${sha}`, {token: a, bytes});
  assert.equal((await s.call('GET', `/v1/blobs/${sha}`, {token: b})).status, 404);
  assert.deepEqual((await s.call('POST', '/v1/blobs/missing', {token: b, body: [sha]})).json, [sha]);
  await s.call('PATCH', '/v1/repos/r/draft', {token: a, body: {version: 0, set: {'a.txt': sha}, remove: []}});
  assert.deepEqual((await s.call('GET', '/v1/repos', {token: b})).json, []);
  // The same file kept by another account is not counted as this one's, nor told to it.
  await s.call('PUT', `/v1/blobs/${sha}`, {token: b, bytes});
  assert.equal(((await s.call('GET', '/v1/repos', {token: a})).json as unknown as {bytes: number}[])[0].bytes, 4);
  assert.equal((await s.call('PUT', '/v1/home/todo', {token: a, body: {value: '[]', version: 0}})).json.version, 1);
  assert.deepEqual((await s.call('GET', '/v1/home/todo', {token: b})).json, {value: null, version: 0});
  // A setting changes only from the version it was read at.
  assert.equal((await s.call('PUT', '/v1/home/todo', {token: a, body: {value: '["x"]', version: 1}})).json.version, 2);
  assert.deepEqual((await s.call('PUT', '/v1/home/todo', {token: a, body: {value: '["y"]', version: 1}})).json, {value: '["x"]', version: 2});
});

test('Home\'s settings answer as why/home/home-sync.json records them, which the app and why are written against', async () => {
  const s = await service();
  const t = await s.start();
  for (const [i, x] of homeSync.exchanges.entries()) {
    const r = await s.call(x.method, x.path, {token: t, body: 'body' in x ? x.body : undefined});
    assert.deepEqual([r.status, r.json], [x.status, x.response], `exchange ${i + 1}: ${x.method} ${x.path}`);
  }
});

test('Health: anyone may ask whether the Remote answers from its database, and is told no more than that', async () => {
  const s = await service();
  assert.deepEqual((await s.call('GET', '/v1/health')).json, {ok: true});
  // A database that does not answer: 503, its error kept in the log, not in the answer.
  const down = {execute: async () => { throw new Error('connect ECONNREFUSED 10.0.0.1:5432 as remote_worker'); }} as unknown as Db;
  const app = createApp({db: down, auth: createAuth({db: down, secret: 'test-secret-'.repeat(4), baseURL: BASE, appOrigin: APP}), bucket: memoryBucket(),
    origins: [APP], providers: [], domain: 'length3.test', baseURL: BASE});
  const error = console.error;
  console.error = () => {};
  try {
    const r = await app.request(`${BASE}/v1/health`);
    assert.equal(r.status, 503);
    assert.doesNotMatch(await r.text(), /ECONNREFUSED|remote_worker/);
  } finally {
    console.error = error;
  }
});

test('Sign-in is held off address by address, the address Cloudflare saw, counted in the database', async () => {
  const db = await fresh();
  // Two of the same app over one database, as two isolates of the Worker are.
  const made = () => createApp({db, auth: createAuth({db, secret: 'test-secret-'.repeat(4), baseURL: BASE, appOrigin: APP, dev: true}),
    bucket: memoryBucket(), origins: [APP], providers: ['dev'], domain: 'length3.test', baseURL: BASE});
  const [a, b] = [made(), made()];
  const signIn = async (app: ReturnType<typeof made>, ip: string) => (await app.request(`${BASE}/api/auth/sign-in/social`, {method: 'POST',
    headers: {Origin: APP, 'Content-Type': 'application/json', 'CF-Connecting-IP': ip}, body: JSON.stringify({provider: 'dev', callbackURL: `${APP}/`})})).status;
  // Three sign-ins in ten seconds from one address, then it waits, in either isolate; another address does not.
  const one = [];
  for (const app of [a, b, a, b]) one.push(await signIn(app, '203.0.113.1'));
  assert.deepEqual(one, [200, 200, 200, 429]);
  assert.equal(await signIn(b, '203.0.113.2'), 200);
  // The count is the database's (an isolate's memory is its own alone), kept by the service's role.
  const kept = await db.transaction(async (tx) => {
    await tx.execute(sql`set local role remote_app`);
    return (await tx.execute(sql`update rate_limit set count = count where key like '203.0.113.%' returning key, count`)).rows;
  });
  assert.deepEqual(kept.map((r) => [String(r.key).split('|')[0], r.count]).sort(), [['203.0.113.1', 3], ['203.0.113.2', 1]]);
});

test('only the app\'s pages may call, and they can read a new session\'s token', async () => {
  const s = await service();
  const ok = await s.call('OPTIONS', '/v1/repos', {headers: {'Access-Control-Request-Method': 'GET'}});
  assert.equal(ok.headers.get('Access-Control-Allow-Origin'), APP);
  const r = await s.call('POST', '/api/auth/sign-in/social', {body: {provider: 'dev', callbackURL: `${APP}/`}});
  assert.equal(r.headers.get('Access-Control-Allow-Credentials'), 'true');
  const other = await s.call('OPTIONS', '/v1/repos', {headers: {Origin: 'http://evil.test', 'Access-Control-Request-Method': 'GET'}});
  assert.notEqual(other.headers.get('Access-Control-Allow-Origin'), 'http://evil.test');
});

test('work on an issue is its own line; submitted, reviewed by version, merged into main', async () => {
  const s = await service();
  const t = await s.start();
  const put = async (text: string) => {
    const bytes = enc.encode(text);
    const sha = await sha256(bytes);
    await s.call('PUT', `/v1/blobs/${sha}`, {token: t, bytes});
    return sha;
  };
  const [readme, issue, fix, fix2, other] = await Promise.all(['# r\n', 'Fix：落ちる\n', 'fixed\n', 'fixed again\n', 'main moved\n'].map(put));
  const draft = (line: string, version: number, set: Record<string, string | null>) =>
    s.call('PATCH', `/v1/repos/r/draft?line=${line}`, {token: t, body: {version, set, remove: []}});
  const commitOn = async (line: string, title: string) => {
    const now = (await s.call('GET', `/v1/repos/r?line=${line}`, {token: t})).json as unknown as {version: number; head: string | null};
    const r = await s.call('POST', `/v1/repos/r/cuts?line=${line}`, {token: t, body: {version: now.version, parent: now.head, title}});
    assert.equal(r.status, 201, JSON.stringify(r.json));
    return r.json.id as string;
  };
  await draft('main', 0, {'README.md': readme, 'issue/001.md': issue});
  const first = await commitOn('main', 'start');
  // Writing to a line nobody started is refused: work begins from its issue.
  assert.equal((await draft('001', 0, {'a.txt': fix})).status, 404);
  const started = await s.call('POST', '/v1/repos/r/lines', {token: t, body: {issue: 'issue/001.md'}});
  assert.equal(started.status, 201);
  assert.deepEqual([started.json.line, started.json.base, started.json.issue], ['001', first, 'issue/001.md']);
  assert.equal(started.json.startedBy, 'Ren');
  // Its draft is read where a device reads it: the line itself (the list of lines carries none).
  assert.ok(!('draft' in started.json));
  assert.deepEqual((await s.call('GET', '/v1/repos/r?line=001', {token: t})).json.draft, {'README.md': readme, 'issue/001.md': issue});
  // Committing on the line leaves main alone.
  assert.equal((await draft('001', 1, {'src/fix.c': fix})).status, 200);
  const c1 = await commitOn('001', 'Fix：落ちる');
  assert.equal(((await s.call('GET', '/v1/repos/r', {token: t})).json as unknown as {head: string}).head, first);
  // Submit change needs the commits pushed.
  assert.equal((await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '001', kind: 'Fix', title: '落ちる'}})).status, 409);
  assert.equal((await s.call('POST', '/v1/repos/r/lines/001/push', {token: t, body: {head: c1}})).status, 200);
  const submitted = await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '001', kind: 'Fix', title: '落ちる'}});
  assert.equal(submitted.status, 201);
  const id = submitted.json.id as string;
  assert.deepEqual([submitted.json.version, submitted.json.state, submitted.json.base, submitted.json.head], [1, 'open', first, c1]);
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${id}/reviews`, {token: t, body: {version: 1, verdict: 'approve', marks: ['src/fix.c:2', 'src/fix.c:2', 7]}})).status, 201);
  // More work, pushed and submitted again: version 2, and the approval is of version 1.
  assert.equal((await draft('001', 2, {'src/fix.c': fix2})).status, 200);
  const c2 = await commitOn('001', 'Fix：落ちる（続き）');
  await s.call('POST', '/v1/repos/r/lines/001/push', {token: t, body: {head: c2}});
  const again = await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '001', kind: 'Fix', title: '落ちる'}});
  assert.deepEqual([again.json.id, again.json.version], [id, 2]);
  assert.deepEqual((again.json.reviews as {version: number; verdict: string; marks: string[]}[]).map((r) => [r.version, r.verdict, r.marks]), [[1, 'approve', ['src/fix.c:2']]]);
  // Merging the old version is refused; merging this one lands on main, with main's own work kept.
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${id}/merge`, {token: t, body: {version: 1}})).status, 409);
  await draft('main', 1, {'notes.txt': other});
  const merged = await s.call('POST', `/v1/repos/r/changes/${id}/merge`, {token: t, body: {version: 2}});
  assert.equal(merged.status, 200, JSON.stringify(merged.json));
  assert.equal(merged.json.state, 'merged');
  const main = (await s.call('GET', '/v1/repos/r', {token: t})).json as unknown as {head: string; draft: Record<string, string>};
  assert.equal(main.head, merged.json.merged);
  assert.equal(main.draft['src/fix.c'], fix2);
  assert.equal(main.draft['notes.txt'], other);
  const log = (await s.call('GET', '/v1/repos/r/log', {token: t})).json as unknown as {id: string; merged: string | null}[];
  assert.deepEqual(log.map((c) => c.merged), [c2, null]);

  // Repo status, every repo asked in one request: what the two routes say of each (asked twice, once), a repo
  // not on the Remote with neither, one turned off as they say it, and only the asker's own: another's of the same name
  // is not theirs to read.
  await s.call('PATCH', '/v1/repos/quiet/draft', {token: t, body: {version: 0, set: {'README.md': readme}, remove: []}});
  const bo = await s.start('Bo');
  await s.call('PUT', `/v1/blobs/${readme}`, {token: bo, bytes: enc.encode('# r\n')});
  await s.call('PATCH', '/v1/repos/theirs/draft', {token: bo, body: {version: 0, set: {'README.md': readme}, remove: []}});
  assert.equal((await s.call('GET', '/v1/repos/theirs/lines', {token: bo})).status, 200);
  const one = async (name: string) => ({name, lines: (await s.call('GET', `/v1/repos/${name}/lines`, {token: t})).json,
    changes: (await s.call('GET', `/v1/repos/${name}/changes`, {token: t})).json});
  const standing = async (...names: string[]) => (await s.call('GET', `/v1/standing?${names.map((n) => `repo=${n}`).join('&')}`, {token: t})).json;
  assert.deepEqual(await standing('r', 'quiet', 'none', 'r', 'theirs'),
    [await one('r'), await one('quiet'), {name: 'none', lines: [], changes: []}, {name: 'theirs', lines: [], changes: []}]);
  assert.equal(((await one('r')).changes as unknown[]).length, 1);
  assert.deepEqual(await standing(), []);
  await s.db.update(schema.repo).set({offAt: new Date()}).where(sql`${schema.repo.name} = 'quiet'`);
  const off = await s.call('GET', '/v1/repos/quiet/lines', {token: t});
  assert.equal(off.status, 410);
  assert.deepEqual(await standing('quiet', 'r'), [{name: 'quiet', status: 410, ...off.json}, await one('r')]);
});

test('a file both sides changed stops the merge; reject is the receiver\'s, reset the submitter\'s', async () => {
  const s = await service();
  const t = await s.start();
  const sha = async (text: string) => {
    const bytes = enc.encode(text);
    const d = await sha256(bytes);
    await s.call('PUT', `/v1/blobs/${d}`, {token: t, bytes});
    return d;
  };
  const [a, b, c, issue] = await Promise.all(['a\n', 'b\n', 'c\n', 'Fix：x\n'].map(sha));
  const head = async (line: string) => (await s.call('GET', `/v1/repos/r?line=${line}`, {token: t})).json as unknown as {version: number; head: string | null};
  const commitOn = async (line: string) => {
    const h = await head(line);
    return (await s.call('POST', `/v1/repos/r/cuts?line=${line}`, {token: t, body: {version: h.version, parent: h.head, title: 'x'}})).json.id as string;
  };
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 0, set: {'f.txt': a, 'issue/001.md': issue, 'issue/002.md': issue}, remove: []}});
  await commitOn('main');
  for (const n of ['001', '002']) await s.call('POST', '/v1/repos/r/lines', {token: t, body: {issue: `issue/${n}.md`}});
  await s.call('PATCH', '/v1/repos/r/draft?line=001', {token: t, body: {version: 1, set: {'f.txt': b}, remove: []}});
  const one = await commitOn('001');
  await s.call('POST', '/v1/repos/r/lines/001/push', {token: t, body: {head: one}});
  await s.call('PATCH', '/v1/repos/r/draft?line=002', {token: t, body: {version: 1, set: {'f.txt': c}, remove: []}});
  const two = await commitOn('002');
  await s.call('POST', '/v1/repos/r/lines/002/push', {token: t, body: {head: two}});
  const x = (await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '001', title: 'one'}})).json.id as string;
  const y = (await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '002', title: 'two'}})).json.id as string;
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${x}/merge`, {token: t, body: {version: 1}})).status, 200);
  const clash = await s.call('POST', `/v1/repos/r/changes/${y}/merge`, {token: t, body: {version: 1}});
  assert.deepEqual([clash.status, clash.json.conflicts], [409, ['f.txt']]);
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${y}/reject`, {token: t, body: {note: 'clashes'}})).json.state, 'rejected');
  // A rejected change is not reset; an open one is, and can be submitted again.
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${y}/reset`, {token: t, body: {}})).status, 409);
  const back = await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '002', title: 'two'}});
  assert.deepEqual([back.json.state, back.json.version], ['open', 2]);
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${y}/reset`, {token: t, body: {}})).json.state, 'reset');
  const list = (await s.call('GET', '/v1/repos/r/changes', {token: t})).json as unknown as {title: string; state: string}[];
  assert.deepEqual(list.map((l) => [l.title, l.state]).sort(), [['one', 'merged'], ['two', 'reset']]);
});

test('main takes commits of its own; a review may ask for changes; what was merged is listed with who handed it in and when; another account reaches none of it', async () => {
  const s = await service();
  const t = await s.start('Sora'), other = await s.start('Mio');
  const sha = async (text: string) => {
    const bytes = enc.encode(text);
    const d = await sha256(bytes);
    await s.call('PUT', `/v1/blobs/${d}`, {token: t, bytes});
    return d;
  };
  const [readme, edited, issue, fix] = await Promise.all(['# r\n', '# r\nmore\n', 'Fix：x\n', 'fixed\n'].map(sha));
  const head = async (line = 'main') => (await s.call('GET', `/v1/repos/r?line=${line}`, {token: t})).json as unknown as {version: number; head: string | null};
  const commitOn = async (line: string, kind: string, title: string) => {
    const h = await head(line);
    const r = await s.call('POST', `/v1/repos/r/cuts?line=${line}`, {token: t, body: {version: h.version, parent: h.head, kind, title, added: 1, removed: 0}});
    assert.equal(r.status, 201, JSON.stringify(r.json));
    return r.json.id as string;
  };
  // Commit on main, named by its line as `why commit r "Docs：…"` names it, once and again after an edit.
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 0, set: {'README.md': readme}, remove: []}});
  const first = await commitOn('main', 'Docs', 'Start');
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 1, set: {'README.md': edited, 'issue/001.md': issue}, remove: []}});
  const second = await commitOn('main', 'Docs', 'Say more');
  const log = (await s.call('GET', '/v1/repos/r/log', {token: t})).json as unknown as {id: string; parent: string | null; kind: string; title: string}[];
  assert.deepEqual(log.map((c) => [c.id, c.parent, c.kind, c.title]), [[second, first, 'Docs', 'Say more'], [first, null, 'Docs', 'Start']]);
  // Each says what it changed from its parent; asked for a summary, no tree comes with it.
  const summary = (await s.call('GET', '/v1/repos/r/log?summary=1', {token: t})).json as unknown as {id: string; files: number; folders: string[]; tree?: object}[];
  assert.deepEqual(summary.map((c) => [c.id, c.files, c.folders, 'tree' in c]), [[second, 2, ['', 'issue'], false], [first, 1, [''], false]]);
  assert.deepEqual((log as unknown as {files: number; tree: object}[]).map((c) => [c.files, typeof c.tree]), [[2, 'object'], [1, 'object']]);
  // A commit on main needs words; another account cannot commit on it, nor read its log.
  const h = await head();
  assert.equal((await s.call('POST', '/v1/repos/r/cuts', {token: t, body: {version: h.version, parent: h.head, title: ' '}})).status, 400);
  assert.notEqual((await s.call('POST', '/v1/repos/r/cuts', {token: other, body: {version: h.version, parent: h.head, title: 'Fix：mine'}})).status, 201);
  assert.deepEqual((await s.call('GET', '/v1/repos/r/log', {token: other})).json, []);
  // An issue's work, handed in: asking for changes is a review of its version, with words and marks.
  await s.call('POST', '/v1/repos/r/lines', {token: t, body: {issue: 'issue/001.md'}});
  await s.call('PATCH', '/v1/repos/r/draft?line=001', {token: t, body: {version: 1, set: {'f.txt': fix}, remove: []}});
  const c1 = await commitOn('001', 'Fix', 'x');
  await s.call('POST', '/v1/repos/r/lines/001/push', {token: t, body: {head: c1}});
  const submitted = await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '001', kind: 'Fix', title: 'x'}});
  const id = submitted.json.id as string;
  const asked = await s.call('POST', `/v1/repos/r/changes/${id}/reviews`, {token: t, body: {version: 1, verdict: 'changes', note: 'Say why.', marks: ['f.txt:0']}});
  assert.equal(asked.status, 201);
  assert.deepEqual((asked.json.reviews as {verdict: string; note: string; marks: string[]; by: string}[]).map((r) => [r.verdict, r.note, r.marks, r.by]), [['changes', 'Say why.', ['f.txt:0'], 'Sora']]);
  assert.equal(asked.json.state, 'open');
  // Another account can neither review it nor see it.
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${id}/reviews`, {token: other, body: {version: 1, verdict: 'changes', note: 'no'}})).status, 404);
  assert.deepEqual((await s.call('GET', '/v1/repos/r/changes', {token: other})).json, []);
  // Approved and merged, it is listed as merged: who handed it in, and when it was merged (after it was handed in).
  await s.call('POST', `/v1/repos/r/changes/${id}/reviews`, {token: t, body: {version: 1, verdict: 'approve'}});
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${id}/merge`, {token: other, body: {version: 1}})).status, 404);
  assert.equal((await s.call('POST', `/v1/repos/r/changes/${id}/merge`, {token: t, body: {version: 1}})).status, 200);
  const list = (await s.call('GET', '/v1/repos/r/changes', {token: t})).json as unknown as {id: string; issue: string; state: string; submittedBy: string; updatedAt: number}[];
  assert.deepEqual(list.map((c) => [c.id, c.issue, c.state, c.submittedBy]), [[id, 'issue/001.md', 'merged', 'Sora']]);
  assert.ok(list[0].updatedAt >= (submitted.json.updatedAt as number));
});

test('an issue\'s own file is committed on main by itself, the rest of the draft left as it was; main\'s commits and merges are pushed', async () => {
  const s = await service();
  const t = await s.start('Sora');
  const sha = async (text: string) => {
    const bytes = enc.encode(text);
    const d = await sha256(bytes);
    await s.call('PUT', `/v1/blobs/${d}`, {token: t, bytes});
    return d;
  };
  const [readme, edited, issue, fix] = await Promise.all(['# r\n', '# r\nmore\n', 'Fix：x\n', 'fixed\n'].map(sha));
  const main = async () => (await s.call('GET', '/v1/repos/r', {token: t})).json as unknown as {version: number; head: string; pushed: string | null; draft: Record<string, string>};
  const tree = async (id: string) => (await s.call('GET', `/v1/repos/r/cuts/${id}`, {token: t})).json.tree;
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 0, set: {'README.md': readme}, remove: []}});
  const start = (await s.call('POST', '/v1/repos/r/cuts', {token: t, body: {version: 1, parent: null, title: 'Start'}})).json.id as string;
  // README changed and an issue written, in the one draft: the issue goes into history alone.
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 1, set: {'README.md': edited, 'issue/001.md': issue}, remove: []}});
  const cut = (body: Record<string, unknown>) => s.call('POST', '/v1/repos/r/cuts', {token: t, body});
  for (const paths of [[], ['../x'], 'issue/001.md', [7]]) assert.equal((await cut({version: 2, parent: start, title: 'x', paths})).status, 400, JSON.stringify(paths));
  const written = await cut({version: 2, parent: start, title: 'Issue #1: Fix：x', paths: ['issue/001.md']});
  assert.equal(written.status, 201);
  const one = written.json.id as string;
  assert.deepEqual(await tree(one), {'README.md': readme, 'issue/001.md': issue});
  // The draft is as it was (README's change still waits for a commit of its own), and main is pushed to the new head.
  const after = await main();
  assert.deepEqual([after.version, after.head, after.pushed, after.draft['README.md']], [2, one, one, edited]);
  // Gone from the draft, it goes from the commit too, and nothing else does.
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 2, set: {}, remove: ['issue/001.md']}});
  const gone = (await cut({version: 3, parent: one, title: 'Issue #1 gone', paths: ['issue/001.md']})).json.id as string;
  assert.deepEqual(await tree(gone), {'README.md': readme});
  // A change merged into main is pushed with it: what its servers see is main's last commit.
  await s.call('POST', '/v1/repos/r/lines', {token: t, body: {issue: 'issue/002.md'}});
  await s.call('PATCH', '/v1/repos/r/draft?line=002', {token: t, body: {version: 1, set: {'f.txt': fix}, remove: []}});
  const work = (await s.call('GET', '/v1/repos/r?line=002', {token: t})).json as unknown as {version: number; head: string};
  const c1 = (await s.call('POST', '/v1/repos/r/cuts?line=002', {token: t, body: {version: work.version, parent: work.head, title: 'fix'}})).json.id as string;
  await s.call('POST', '/v1/repos/r/lines/002/push', {token: t, body: {head: c1}});
  const id = (await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '002', kind: 'Fix', title: 'y'}})).json.id as string;
  await s.call('POST', `/v1/repos/r/changes/${id}/reviews`, {token: t, body: {version: 1, verdict: 'approve'}});
  const merged = (await s.call('POST', `/v1/repos/r/changes/${id}/merge`, {token: t, body: {version: 1}})).json.merged as string;
  const end = await main();
  assert.deepEqual([end.head, end.pushed], [merged, merged]);
});

test('Inbox: an address is claimed or published by its domain; messages are small, and strangers are held to a few', async () => {
  const s = await service({'_length3.example.org': ['some other record'], '_length3.elsewhere.example': ['v=length3; remote=remote.elsewhere.example; proof=x']});
  const ren = await s.start('Ren'), mio = await s.start('Mio');
  // Each has a username from the first sign-in, made of what they are called; nobody has another's.
  const me = async (t: string) => ((await s.call('GET', '/v1/inbox/me', {token: t})).json as unknown as {addresses: {address: string}[]}).addresses.map((a) => a.address);
  assert.deepEqual([await me(ren), await me(mio)], [['ren@length3.test'], ['mio@length3.test']]);
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: mio, body: {name: 'ren'}})).status, 409);
  assert.equal((await s.call('PUT', '/v1/inbox/username', {token: mio, body: {name: 'ren'}})).status, 409);
  // A name on another domain needs that domain's DNS to say so, with a proof made for this account.
  const unpublished = await s.call('POST', '/v1/inbox/addresses', {token: mio, body: {name: 'mio', domain: 'example.org'}});
  const record = unpublished.json.publish as unknown as {name: string; type: string; value: string};
  assert.deepEqual([unpublished.status, record.name, record.type], [409, '_length3.example.org', 'TXT']);
  assert.match(record.value, /^v=length3; remote=remote\.test; proof=[a-z2-7]{26}$/);
  // The same domain's record for another account does not do for this one.
  const renRecord = (await s.call('GET', '/v1/inbox/domains/example.org', {token: ren})).json as unknown as {value: string; found: boolean};
  assert.notEqual(renRecord.value, record.value);
  s.publish('_length3.example.org', renRecord.value);
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: mio, body: {name: 'mio', domain: 'example.org'}})).status, 409);
  s.publish('_length3.example.org', record.value);
  assert.equal(((await s.call('GET', '/v1/inbox/domains/example.org', {token: mio})).json as unknown as {found: boolean}).found, true);
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: mio, body: {name: 'mio', domain: 'example.org'}})).status, 201);
  assert.deepEqual((await s.call('GET', '/v1/inbox/lookup?address=mio@example.org', {token: ren})).json, {address: 'mio@example.org', reachable: true});
  assert.equal(((await s.call('GET', '/v1/inbox/lookup?address=x@nowhere.example', {token: ren})).json).reachable, false);
  // A domain held by another Remote is found through its record, and said to be elsewhere.
  assert.match(String((await s.call('GET', '/v1/inbox/lookup?address=xy@elsewhere.example', {token: ren})).json.why), /another Remote/);
  // Ren writes: a request to Mio, of which Mio holds only a few unanswered.
  const sent = await s.call('POST', '/v1/inbox/messages', {token: ren, body: {to: 'mio@example.org', type: 'review', target: {repo: 'notes', change: 'abc'}, body: 'could you look?'}});
  assert.deepEqual([sent.status, sent.json.request], [201, true]);
  for (let i = 0; i < 2; i++) await s.call('POST', '/v1/inbox/messages', {token: ren, body: {to: 'mio@example.org', body: `again ${i}`}});
  assert.equal((await s.call('POST', '/v1/inbox/messages', {token: ren, body: {to: 'mio@example.org', body: 'and again'}})).status, 429);
  assert.equal((await s.call('POST', '/v1/inbox/messages', {token: ren, body: {to: 'mio@example.org', body: 'x'.repeat(4001)}})).status, 400);
  // Live chat needs both to have accepted: not yet.
  assert.equal((await s.call('POST', '/v1/inbox/signals', {token: ren, body: {to: 'mio@example.org', session: 's1', kind: 'offer', data: 'sdp'}})).status, 403);
  const threads = (await s.call('GET', '/v1/inbox/threads', {token: mio})).json as unknown as {address: string; state: string; unread: number; last: {type: string}}[];
  assert.deepEqual(threads.map((t) => [t.address, t.state, t.unread]), [['ren@length3.test', 'request', 3]]);
  const thread = (await s.call('GET', '/v1/inbox/threads/ren@length3.test', {token: mio})).json as unknown as {messages: {type: string; target: object}[]};
  assert.deepEqual([thread.messages[0].type, thread.messages[0].target], ['review', {repo: 'notes', change: 'abc'}]);
  // Mio accepts: now both ways, so signalling may pass, and is taken once.
  await s.call('POST', '/v1/inbox/contacts', {token: mio, body: {address: 'ren@length3.test', state: 'accepted'}});
  assert.equal((await s.call('POST', '/v1/inbox/signals', {token: ren, body: {to: 'mio@example.org', session: 's1', kind: 'offer', data: 'sdp'}})).status, 201);
  const got = (await s.call('POST', '/v1/inbox/signals/take', {token: mio, body: {from: 'ren@length3.test'}})).json as unknown as {from: string; kind: string}[];
  assert.deepEqual(got.map((g) => [g.from, g.kind]), [['ren@length3.test', 'offer']]);
  assert.deepEqual((await s.call('POST', '/v1/inbox/signals/take', {token: mio, body: {from: 'ren@length3.test'}})).json, []);
  // Blocked: nothing more arrives.
  await s.call('POST', '/v1/inbox/contacts', {token: mio, body: {address: 'ren@length3.test', state: 'blocked'}});
  assert.equal((await s.call('POST', '/v1/inbox/messages', {token: ren, body: {to: 'mio@example.org', body: 'hello?'}})).status, 403);
  // The Remote's own domain answers for one name, never with a list.
  const wk = await s.call('GET', '/.well-known/length3?name=ren');
  assert.deepEqual(wk.json, {remote: BASE, name: 'ren'});
  assert.deepEqual((await s.call('GET', '/.well-known/length3')).json, {remote: BASE});
});

test('Servers: people who know each other, boards with talk and a TODO kept together', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio'), kai = await s.start('Kai');
  // A server is made by anyone (each has a username from the first sign-in), and comes with a first board.
  const made = await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip', board: 'plan'}});
  assert.equal(made.status, 201);
  const sid = made.json.id as string, bid = (made.json.boards as {id: string}[])[0].id;
  // Others are not in it, and do not see it.
  assert.equal((await s.call('GET', `/v1/boards/${bid}`, {token: mio})).status, 404);
  // Only a contact can be added: someone one knows, who knows one back.
  assert.equal((await s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: 'mio@length3.test'}})).status, 403);
  await s.call('POST', '/v1/inbox/contacts', {token: ren, body: {address: 'mio@length3.test', state: 'accepted'}});
  assert.equal((await s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: 'mio@length3.test'}})).status, 403);
  await s.call('POST', '/v1/inbox/contacts', {token: mio, body: {address: 'ren@length3.test', state: 'accepted'}});
  const added = await s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: 'mio@length3.test'}});
  assert.deepEqual((added.json as unknown as {address: string}[]).map((p) => p.address), ['ren@length3.test', 'mio@length3.test']);
  assert.deepEqual(((await s.call('GET', '/v1/servers', {token: mio})).json as unknown as {name: string}[]).map((x) => x.name), ['Trip']);
  // In at once, Mio is told by the Remote: a notice in the conversation with Ren, about the server, unread; once,
  // not again when Ren adds Mio again; and no client can write one (a notice it sends is kept as a plain message).
  type Said = {mine: boolean; target: Record<string, unknown>; body: string; read: boolean};
  const told = () => s.call('GET', '/v1/inbox/threads/ren@length3.test', {token: mio}).then((r) => (r.json as unknown as {messages: Said[]}).messages);
  assert.deepEqual((await told()).map((m) => [m.mine, m.target, m.body, m.read]),
    [[false, {server: sid, notice: 'added', name: 'Trip'}, 'ren@length3.test added you to Trip.', false]]);
  const threads = (await s.call('GET', '/v1/inbox/threads', {token: mio})).json as unknown as {unread: number; last: {target: Record<string, unknown>}}[];
  assert.deepEqual([threads[0].unread, threads[0].last.target.notice], [1, 'added']);
  await s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: 'mio@length3.test'}});
  assert.equal((await told()).length, 1);
  await s.call('POST', '/v1/inbox/messages', {token: ren, body: {to: 'mio@length3.test', body: 'hi', target: {server: sid, notice: 'added', name: 'Trip'}}});
  assert.deepEqual((await told()).at(-1)!.target, {server: sid});

  // Its TODO, kept together item by item: a new item takes its fields; a change sends only what changed.
  const item = (t: string, id: string, body: unknown) => s.call('PUT', `/v1/boards/${bid}/todos/${id}`, {token: t, body});
  assert.equal((await item(ren, 'a1', {title: 'Book the inn', place: 1, created: 1})).status, 201);
  assert.equal((await item(mio, 'b2', {kind: 'Ask', title: 'Who drives?', place: 2, created: 2})).status, 201);
  assert.equal((await item(kai, 'c3', {title: 'not in it', place: 3})).status, 404);
  // Ren ticks the item while Mio writes its detail: both stay.
  await item(ren, 'a1', {done: true});
  await item(mio, 'a1', {detail: 'two nights, near the station'});
  // An item put between two takes a place between theirs.
  await item(ren, 'm1', {title: 'Train times', place: 1.5, created: 3});
  type Item = {id: string; kind: string | null; title: string; detail: string; done: boolean; by: string};
  const list = (await s.call('GET', `/v1/boards/${bid}/todos`, {token: mio})).json as unknown as Item[];
  assert.deepEqual(list.map((x) => [x.id, x.kind, x.title, x.detail, x.done, x.by]), [
    ['a1', null, 'Book the inn', 'two nights, near the station', true, 'ren@length3.test'],
    ['m1', null, 'Train times', '', false, 'ren@length3.test'],
    ['b2', 'Ask', 'Who drives?', '', false, 'mio@length3.test']]);
  assert.equal((await item(ren, 'a1', {kind: 'not a kind!'})).status, 400);
  assert.equal((await item(ren, 'a1', {title: 'x'.repeat(201)})).status, 400);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/todos/m1`, {token: mio})).status, 204);
  // A second board, removed by the server's owner: held 30 days, answering nothing, back at once with its TODO.
  const other = (await s.call('POST', `/v1/servers/${sid}/boards`, {token: mio, body: {name: 'food'}})).json.id as string;
  // Two boards of one name are one too many to tell apart, whatever its case; made or renamed to.
  const twice = await s.call('POST', `/v1/servers/${sid}/boards`, {token: mio, body: {name: 'Food'}});
  assert.deepEqual([twice.status, twice.json.error], [409, 'A board with that name already exists']);
  assert.equal((await s.call('PATCH', `/v1/boards/${bid}`, {token: mio, body: {name: 'FOOD'}})).status, 409);
  await s.call('PUT', `/v1/boards/${other}/todos/f1`, {token: mio, body: {title: 'ramen', place: 1, created: 1}});
  assert.equal((await s.call('DELETE', `/v1/boards/${other}`, {token: mio})).status, 403);
  const removed = await s.call('DELETE', `/v1/boards/${other}`, {token: ren});
  assert.ok((removed.json.until as number) > Date.now() + 29 * 86_400_000);
  assert.equal((await s.call('GET', `/v1/boards/${other}/todos`, {token: mio})).status, 404);
  const listed = ((await s.call('GET', '/v1/servers', {token: mio})).json as unknown as {boards: {name: string; gone?: number}[]}[])[0].boards;
  assert.deepEqual(listed.map((b) => [b.name, !!b.gone]), [['plan', false], ['food', true]]);
  assert.equal((await s.call('POST', `/v1/boards/${other}/back`, {token: mio})).status, 403);
  assert.equal((await s.call('POST', `/v1/boards/${other}/back`, {token: ren})).status, 200);
  assert.equal(((await s.call('GET', `/v1/boards/${other}/todos`, {token: mio})).json as unknown as {title: string}[])[0].title, 'ramen');

  // The talk around it, newest first a page at a time.
  for (const [t, b] of [[ren, 'Kyoto first?'], [mio, 'yes'], [ren, 'booked']] as const) assert.equal((await s.call('POST', `/v1/boards/${bid}/posts`, {token: t, body: {body: b}})).status, 201);
  const page = (await s.call('GET', `/v1/boards/${bid}/posts?limit=2`, {token: mio})).json as unknown as {posts: {id: string; by: string; body: string; mine?: boolean}[]; more: boolean};
  assert.deepEqual(page.posts.map((p) => [p.by, p.body]), [['ren@length3.test', 'booked'], ['mio@length3.test', 'yes']]);
  assert.equal(page.more, true);
  // A post is taken down by its writer (or the server's owner), no one else.
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/posts/${page.posts[0].id}`, {token: mio})).status, 404);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/posts/${page.posts[1].id}`, {token: ren})).status, 204);
  // Taken home as text: the TODO, then the talk.
  const home = await s.call('GET', `/v1/boards/${bid}/archive`, {token: mio});
  assert.equal(home.status, 200);
  assert.match(home.text, /^# Trip \/ plan\n\n## TODO\n\n- \[x\] Book the inn\n  two nights, near the station\n- \[ \] Ask：Who drives\?\n\n## Discussion\n/);
  assert.match(home.text, /ren: Kyoto first\?\n.*ren: booked\n/);
  assert.ok(!home.text.includes(': yes'));
  assert.ok(!(await s.call('GET', `/v1/boards/${bid}/archive?talk=0`, {token: mio})).text.includes('Discussion'));
  assert.ok(!(await s.call('GET', `/v1/boards/${bid}/archive?todo=0`, {token: mio})).text.includes('## TODO'));

  // Closed, nobody else reads it; opened, anyone does, signed in or not.
  assert.equal((await s.call('GET', `/v1/open/${bid}/posts`)).status, 404);
  // How far it is open is its server's owner's to say.
  assert.equal((await s.call('PATCH', `/v1/boards/${bid}`, {token: mio, body: {open: true}})).status, 403);
  assert.equal((await s.call('PATCH', `/v1/boards/${bid}`, {token: ren, body: {open: true}})).status, 200);
  assert.deepEqual(((await s.call('GET', '/v1/open')).json as unknown as {name: string}[]).map((b) => b.name), ['plan']);
  assert.equal(((await s.call('GET', `/v1/open/${bid}/posts`)).json as unknown as {posts: unknown[]}).posts.length, 2);
  assert.equal(((await s.call('GET', `/v1/open/${bid}/todos`)).json as unknown as unknown[]).length, 2);
  // A guest writes once one of its people has invited them, and only where guests are taken.
  assert.equal((await s.call('POST', `/v1/boards/${bid}/invites`, {token: mio})).status, 409);
  await s.call('PATCH', `/v1/boards/${bid}`, {token: ren, body: {guests: true}});
  const inv = await s.call('POST', `/v1/boards/${bid}/invites`, {token: mio});
  assert.equal(inv.status, 201);
  assert.equal(inv.json.link, `${APP}/#guest=${bid}.${inv.json.invite}`);
  const ok = await s.call('POST', `/v1/open/${bid}/guest`, {body: {invite: inv.json.invite, name: 'Aki'}});
  assert.deepEqual([ok.status, ok.json.as], [200, 'Aki']);
  assert.equal((await s.call('POST', `/v1/open/${bid}/posts`, {body: {body: 'can I come?'}})).status, 403);
  const g = await s.call('POST', `/v1/open/${bid}/posts`, {body: {body: 'can I come?'}, headers: {'X-Guest': ok.json.token as string}});
  assert.deepEqual([g.status, g.json.by, g.json.guest], [201, 'Aki', true]);
  // A guest writes for a while: the token is a lease.
  const {eq} = await import('drizzle-orm');
  await s.db.update(schema.guest).set({tokenUntil: new Date(Date.now() - 1000)}).where(eq(schema.guest.name, 'Aki'));
  assert.equal((await s.call('POST', `/v1/open/${bid}/posts`, {body: {body: 'still?'}, headers: {'X-Guest': ok.json.token as string}})).status, 403);
  // Leaving: the owner leaves, and the server is the one who came next's.
  assert.equal((await s.call('DELETE', `/v1/servers/${sid}/people/ren@length3.test`, {token: ren})).status, 204);
  // Removed, it is held: it answers nothing, its name is held for it, and its owner may bring it back.
  assert.equal((await s.call('DELETE', `/v1/servers/${sid}`, {token: mio})).status, 200);
  assert.equal((await s.call('GET', `/v1/boards/${bid}`, {token: mio})).status, 404);
  assert.equal((await s.call('GET', `/v1/open/${bid}/posts`)).status, 404);
  assert.equal((await s.call('POST', '/v1/servers', {token: kai, body: {name: 'Trip'}})).status, 409);
  assert.deepEqual(((await s.call('GET', '/v1/servers?gone=1', {token: mio})).json as unknown as {address: string}[]).map((x) => x.address), ['trip@length3.test']);
  assert.equal((await s.call('POST', `/v1/servers/${sid}/back`, {token: kai})).status, 404);
  assert.equal((await s.call('POST', `/v1/servers/${sid}/back`, {token: mio})).status, 200);
  assert.equal((await s.call('GET', `/v1/boards/${bid}`, {token: mio})).status, 200);
});

test('Who sees a repo: its owner, the servers it is shown in, or everyone, under a name that need not be its owner\'s', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio'), kai = await s.start('Kai');
  for (const [t, n] of [[ren, 'ren'], [mio, 'mio'], [kai, 'kai']] as const) await s.call('POST', '/v1/inbox/addresses', {token: t, body: {name: n}});
  // Ren's repo, committed, then changed and not committed: what others see is main's last commit (a commit on main
  // pushes it), never its draft.
  const put = async (t: string, text: string) => {
    const bytes = enc.encode(text);
    const sha = await sha256(bytes);
    await s.call('PUT', `/v1/blobs/${sha}`, {token: t, bytes});
    return sha;
  };
  const [readme, later, secret] = await Promise.all(['# hello\n', '# hello again\n', 'not in any tree\n'].map((x) => put(ren, x)));
  const commit = async (t: string, set: Record<string, string>, title: string) => {
    const now = (await s.call('GET', '/v1/repos/hello', {token: t})).json as unknown as {version?: number; head?: string | null};
    const version = now.version ?? 0;
    await s.call('PATCH', '/v1/repos/hello/draft', {token: t, body: {version, set, remove: []}});
    return (await s.call('POST', '/v1/repos/hello/cuts', {token: t, body: {version: version + 1, parent: now.head ?? null, title}})).json.id as string;
  };
  const first = await commit(ren, {'README.md': readme}, 'start');
  const main = (await s.call('GET', '/v1/repos/hello', {token: ren})).json as unknown as {version: number; head: string; pushed: string};
  assert.deepEqual([main.head, main.pushed], [first, first]);
  await s.call('PATCH', '/v1/repos/hello/draft', {token: ren, body: {version: main.version, set: {'README.md': later}, remove: []}});
  const see = (as: string, t?: string) => s.call('GET', `/v1/seen/${as.replace(':', '/')}`, {token: t});
  const state = async () => ((await s.call('GET', '/v1/seen', {token: ren})).json as unknown as {seen: string; servers: {name: string}[]; as: string | null}[])[0];
  const seen = (body: unknown) => s.call('PUT', '/v1/repos/hello/seen', {token: ren, body});
  // Private at first: only Ren sees it.
  assert.deepEqual([(await state()).seen, (await see('ren@length3.test:hello', ren)).status, (await see('ren@length3.test:hello', mio)).status], ['private', 200, 404]);
  // Asked again by one who has it, it is 304, its tree not made; and only by one who may see it.
  const tag = (await see('ren@length3.test:hello', ren)).headers.get('ETag')!;
  const again = (t: string) => s.call('GET', '/v1/seen/ren@length3.test/hello', {token: t, headers: {'If-None-Match': tag}});
  assert.deepEqual([(await again(ren)).status, (await again(mio)).status], [304, 404]);
  // Shown in a server: its people see it, and whose it is; nobody else does.
  await s.call('POST', '/v1/inbox/contacts', {token: ren, body: {address: 'mio@length3.test', state: 'accepted'}});
  await s.call('POST', '/v1/inbox/contacts', {token: mio, body: {address: 'ren@length3.test', state: 'accepted'}});
  const sid = (await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip', address: 'trip'}})).json.id as string;
  await s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: 'mio@length3.test'}});
  assert.equal((await s.call('POST', `/v1/servers/${sid}/repos`, {token: mio, body: {repo: 'hello'}})).status, 404);
  assert.equal((await s.call('POST', `/v1/servers/${sid}/repos`, {token: ren, body: {repo: 'hello'}})).status, 201);
  assert.deepEqual([(await state()).seen, (await state()).servers.map((x) => x.name)], ['servers', ['Trip']]);
  const listed = (await s.call('GET', `/v1/servers/${sid}/repos`, {token: mio})).json as unknown as {owner: string; name: string; mine: boolean}[];
  assert.deepEqual(listed.map((r) => [r.owner, r.name, r.mine]), [['ren@length3.test', 'hello', false]]);
  const shown = await see('ren@length3.test:hello', mio);
  assert.deepEqual([shown.status, shown.json.owner, shown.json.title, shown.json.tree], [200, 'ren@length3.test', 'start', {'README.md': readme}]);
  const file = (path: string) => s.call('GET', `/v1/seen/ren@length3.test/hello/file?path=${encodeURIComponent(path)}`, {token: mio});
  // Only what is in the tree it was pushed to, by its path: not the draft after it, nor any other blob of Ren's.
  assert.equal((await file('README.md')).text, '# hello\n');
  assert.deepEqual(await Promise.all([later, secret, '../README.md', ''].map(async (p) => (await file(p)).status)), [404, 404, 404, 404]);
  assert.equal((await see('ren@length3.test:hello', kai)).status, 404);
  // Taken off the list by Ren or the server's owner; Mio may not.
  assert.equal((await s.call('DELETE', `/v1/servers/${sid}/repos/ren@length3.test/hello`, {token: mio})).status, 403);
  // From the server to everyone: it is seen as the server's, and nothing it answers names Ren.
  const pub = await seen({seen: 'everyone'});
  assert.deepEqual([pub.json.seen, pub.json.as], ['everyone', 'trip@length3.test:hello']);
  const out = await see('trip@length3.test:hello');
  assert.equal(out.status, 200);
  assert.ok(!JSON.stringify(out.json).includes('ren'), JSON.stringify(out.json));
  assert.equal((await s.call('GET', `/v1/seen/trip@length3.test/hello/file?path=README.md`)).text, '# hello\n');
  // Ren's own name does not open it to everyone: that would tie the two together.
  assert.deepEqual([(await see('ren@length3.test:hello')).status, (await see('ren@length3.test:hello', kai)).status], [404, 404]);
  // A face's names are one namespace: Mio's hello cannot also be trip:hello.
  const mine = await put(mio, '# mio\n');
  await commit(mio, {'README.md': mine}, 'mio');
  await s.call('POST', `/v1/servers/${sid}/repos`, {token: mio, body: {repo: 'hello'}});
  const clash = await s.call('PUT', '/v1/repos/hello/seen', {token: mio, body: {seen: 'everyone', as: sid}});
  assert.deepEqual([clash.status, clash.json.error], [409, 'Username already taken']);
  // Taken down, it is held for Ren a while: nobody else's repo answers to it meanwhile.
  assert.equal((await seen({seen: 'servers', servers: [sid]})).json.seen, 'servers');
  assert.equal((await see('trip@length3.test:hello')).status, 404);
  const held = await s.call('PUT', '/v1/repos/hello/seen', {token: mio, body: {seen: 'everyone', as: sid}});
  assert.deepEqual([held.status, held.json.error], [409, 'Name recently released; temporarily reserved for prior owner.']);
  assert.equal((await seen({seen: 'everyone', as: sid})).status, 200);
  // Made public by Ren as Ren: then Ren's name is its face, by choice.
  assert.equal((await seen({seen: 'everyone', as: 'me'})).json.as, 'ren@length3.test:hello');
  assert.deepEqual([(await see('ren@length3.test:hello')).status, (await see('trip@length3.test:hello')).status], [200, 404]);
  // Choices are only among servers one is in.
  assert.equal((await seen({seen: 'servers', servers: []})).status, 400);
  assert.equal((await seen({seen: 'servers', servers: ['nope']})).status, 403);
  // Private again: off every list, and its face taken down.
  assert.equal((await seen({seen: 'private'})).json.seen, 'private');
  assert.deepEqual([(await see('ren@length3.test:hello')).status, (await see('ren@length3.test:hello', mio)).status], [404, 404]);
  // A share lasts as long as its owner's place: Ren leaves, and what was public as Trip ends with it.
  await seen({seen: 'everyone', as: sid});
  assert.equal((await see('trip@length3.test:hello')).status, 200);
  assert.equal((await s.call('DELETE', `/v1/servers/${sid}/people/ren@length3.test`, {token: ren})).status, 204);
  assert.equal((await see('trip@length3.test:hello')).status, 404);
  assert.deepEqual(((await s.call('GET', `/v1/servers/${sid}/repos`, {token: mio})).json as unknown as {owner: string}[]).map((r) => r.owner), ['mio@length3.test']);
});

test('Names: people and servers share one namespace; a name let go is held for its owner; a domain that stops naming the Remote stops answering', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio');
  // A server's name and a person's (Ren's username, ren) are in one namespace.
  const made = await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Book club', address: 'books'}});
  assert.equal(made.json.address, 'books@length3.test');
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: mio, body: {name: 'books'}})).status, 409);
  assert.equal((await s.call('POST', '/v1/servers', {token: mio, body: {name: 'Ren', address: 'ren'}})).status, 409);
  assert.equal(((await s.call('GET', '/v1/inbox/lookup?address=books@length3.test', {token: mio})).json as unknown as {reachable: boolean}).reachable, false);
  // A name besides one's username, let go: it answers no more, nobody else may take it while it is held, and its
  // owner may take it back.
  const reachable = async (a: string) => ((await s.call('GET', `/v1/inbox/lookup?address=${a}`, {token: mio})).json as unknown as {reachable: boolean}).reachable;
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: ren, body: {name: 'rn'}})).status, 201);
  assert.equal((await s.call('DELETE', '/v1/inbox/addresses/rn@length3.test', {token: mio})).status, 404);
  assert.equal((await s.call('DELETE', '/v1/inbox/addresses/rn@length3.test', {token: ren})).status, 200);
  assert.equal(await reachable('rn@length3.test'), false);
  const held = await s.call('POST', '/v1/inbox/addresses', {token: mio, body: {name: 'rn'}});
  assert.deepEqual([held.status, held.json.error], [409, 'Name recently released; temporarily reserved for prior owner.']);
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: ren, body: {name: 'rn'}})).status, 201);
  // Held long enough, it is anyone's.
  const {eq} = await import('drizzle-orm');
  await s.call('DELETE', '/v1/inbox/addresses/rn@length3.test', {token: ren});
  await s.db.update(schema.address).set({releasedAt: new Date(Date.now() - 31 * 86_400_000)}).where(eq(schema.address.address, 'rn@length3.test'));
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: mio, body: {name: 'rn'}})).status, 201);
  // A username is changed, never let go; the one it was is held for its owner the same, theirs to change back to.
  const lettingGo = await s.call('DELETE', '/v1/inbox/addresses/ren@length3.test', {token: ren});
  assert.deepEqual([lettingGo.status, lettingGo.json.error], [409, 'Usernames can be changed, but not relinquished']);
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: ren, body: {name: 'rx'}})).status, 201);
  assert.deepEqual((await s.call('PUT', '/v1/inbox/username', {token: ren, body: {name: '@Ren-B'}})).json, {address: 'ren-b@length3.test'});
  // Changed, it stays their first name here, before the one claimed beside it.
  assert.deepEqual(((await s.call('GET', '/v1/inbox/me', {token: ren})).json.addresses as {address: string}[]).map((x) => x.address), ['ren-b@length3.test', 'rx@length3.test']);
  assert.deepEqual([await reachable('ren@length3.test'), await reachable('ren-b@length3.test')], [false, true]);
  assert.equal((await s.call('PUT', '/v1/inbox/username', {token: mio, body: {name: 'ren'}})).status, 409);
  assert.equal((await s.call('PUT', '/v1/inbox/username', {token: ren, body: {name: 'ren'}})).status, 200);
  assert.deepEqual([await reachable('ren@length3.test'), await reachable('ren-b@length3.test')], [true, false]);
  // Twice an hour at most, so nobody holds a row of names by changing through them.
  const third = await s.call('PUT', '/v1/inbox/username', {token: ren, body: {name: 'ren-c'}});
  assert.deepEqual([third.status, third.json.error], [429, 'Username can only be changed twice per hour']);
  // A name on one's own domain answers while its DNS names this Remote for its owner.
  const rec = (await s.call('GET', '/v1/inbox/domains/ren.dev', {token: ren})).json as unknown as {name: string; value: string};
  s.publish(rec.name, rec.value);
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: ren, body: {name: 'ren', domain: 'ren.dev'}})).status, 201);
  assert.equal(((await s.call('GET', '/v1/inbox/lookup?address=ren@ren.dev', {token: mio})).json as unknown as {reachable: boolean}).reachable, true);
  s.unpublish(rec.name);
  const gone = (await s.call('GET', '/v1/inbox/lookup?address=ren@ren.dev', {token: mio})).json as unknown as {reachable: boolean; why: string};
  assert.deepEqual([gone.reachable, gone.why], [false, 'Domain no longer points to this Remote']);
  assert.ok(((await s.call('GET', '/v1/inbox/me', {token: ren})).json.addresses as {address: string; lapsed?: boolean}[]).find((a) => a.address === 'ren@ren.dev')?.lapsed);
});

test('A username from the first sign-in: what they are called, as a name is written, the next free one if taken', async () => {
  const s = await service();
  const of = async (t: string) => ((await s.call('GET', '/v1/inbox/me', {token: t})).json as unknown as {addresses: {address: string}[]}).addresses.map((a) => a.address);
  const ren = await s.start('Ren'), another = await s.start('Ren!'), zoe = await s.start('Zoë Ada'), yamada = await s.start('山田');
  assert.deepEqual([await of(ren), await of(another), await of(zoe), await of(yamada)],
    [['ren@length3.test'], ['ren2@length3.test'], ['zoe-ada@length3.test'], ['user@length3.test']]);
  // An account given none at sign-up (the Remote was busy) is given one the first time it needs one; a handle
  // written on Home comes before what the provider calls them.
  const kai = await s.start('Kai');
  await s.db.execute(sql`delete from address where address = 'kai@length3.test'`);
  await s.call('PUT', '/v1/home/profile', {token: kai, body: {value: JSON.stringify({name: 'Kai', handle: 'kai.dev', bio: ''}), version: 0}});
  const made = await s.call('POST', '/v1/servers', {token: kai, body: {name: 'Trip'}});
  assert.equal(made.status, 201, made.text);
  assert.deepEqual(await of(kai), ['kai.dev@length3.test']);
});

test('Names on the Remote: first come, their owner\'s with no term to renew; let go, held a while; a code finds whoever has it', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio');
  // Each is given theirs at the first sign-in, made of what they are called.
  type Me = {code: string; addresses: {address: string}[]};
  const me = (await s.call('GET', '/v1/inbox/me', {token: ren})).json as unknown as Me;
  assert.deepEqual(me.addresses.map((a) => a.address), ['ren@length3.test']);
  assert.match(me.code, /^\d{6}$/);
  // Found by its name alone, or by its code; a code is only ever one principal's.
  const look = async (q: string) => (await s.call('GET', `/v1/inbox/lookup?address=${q}`, {token: mio})).json as unknown as {reachable: boolean; address?: string};
  assert.deepEqual(await look('ren'), {address: 'ren@length3.test', reachable: true});
  assert.deepEqual(await look(me.code), {address: 'ren@length3.test', reachable: true});
  assert.equal((await s.call('GET', '/v1/inbox/me', {token: ren})).json.code, me.code);
  assert.notEqual(((await s.call('GET', '/v1/inbox/me', {token: mio})).json as unknown as Me).code, me.code);
  // A message reaches a code as it does a name.
  assert.equal((await s.call('POST', '/v1/inbox/messages', {token: mio, body: {to: me.code, body: 'hi'}})).status, 201);
  // Changed, the one it was answers no one, and is held for Ren a while: nobody else may claim it, Ren changes back.
  // The code stays theirs, and finds them by the new.
  assert.equal((await s.call('PUT', '/v1/inbox/username', {token: ren, body: {name: 'ren-x'}})).status, 200);
  assert.equal((await look('ren')).reachable, false);
  assert.deepEqual(await look(me.code), {address: 'ren-x@length3.test', reachable: true});
  const held = await s.call('POST', '/v1/inbox/addresses', {token: mio, body: {name: 'ren'}});
  assert.deepEqual([held.status, held.json.error], [409, 'Name recently released; temporarily reserved for prior owner.']);
  assert.equal((await s.call('PUT', '/v1/inbox/username', {token: ren, body: {name: 'ren'}})).status, 200);
  assert.equal((await look('ren')).reachable, true);
  // There is no term: nothing to renew, here or for a server.
  assert.equal((await s.call('POST', '/v1/inbox/addresses/ren@length3.test/renew', {token: ren})).status, 404);
  // A server's name the same; it has a code too.
  const made = await s.call('POST', '/v1/servers', {token: mio, body: {name: 'Trip', address: 'trip'}});
  assert.match(made.json.code as string, /^\d{6}$/);
  assert.equal(made.json.until, undefined);
  assert.equal(((await s.call('GET', '/v1/servers', {token: mio})).json as unknown as {code: string}[])[0].code, made.json.code);
});

// ---- What the review of this service found, each kept fixed by a test ----


test('Guessing: codes that find people are looked up so many an hour', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio');
  await named(s, [ren, 'ren'], [mio, 'mio']);
  const code = (await s.call('GET', '/v1/inbox/me', {token: ren})).json.code as string;
  const lookup = async (a: string) => (await s.call('GET', `/v1/inbox/lookup?address=${a}`, {token: mio}));
  // Someone is found by their code; everyone is not read off by trying every code.
  assert.equal((await lookup(code)).json.address, 'ren@length3.test');
  const tried = [];
  for (let i = 0; i < 30; i++) tried.push((await lookup(String(100000 + i))).status);
  assert.deepEqual([tried.filter((x) => x === 200).length, tried.at(-1)], [29, 429]);
  // As in every way a code is taken (here, accepting someone by it), and only codes: a name is still looked up.
  assert.equal((await s.call('POST', '/v1/inbox/contacts', {token: mio, body: {address: code}})).status, 429);
  assert.equal((await lookup('ren')).json.address, 'ren@length3.test');
  assert.equal((await s.call('GET', `/v1/inbox/lookup?address=${code}`, {token: ren})).status, 200);
});

test('Consent: nobody is put in a server by someone they have not accepted, or have blocked; being put in servers never stops anyone making one', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio'), kai = await s.start('Kai');
  await named(s, [ren, 'ren'], [mio, 'mio'], [kai, 'kai']);
  const sid = (await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip'}})).json.id as string;
  const add = (who: string) => s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: `${who}@length3.test`}});
  // Kai blocked Ren; Ren accepting Kai on Ren's own side does not put Kai in.
  await accept(s, kai, 'ren', 'blocked');
  await accept(s, ren, 'kai');
  const refused = await add('kai');
  assert.deepEqual([refused.status, refused.json.error], [403, 'Only existing contacts can be invited']);
  // Nor someone who has not accepted Ren; when both sides have, they are in.
  await accept(s, ren, 'mio');
  assert.equal((await add('mio')).status, 403);
  await accept(s, mio, 'ren');
  assert.equal((await add('mio')).status, 201);
  assert.deepEqual((await s.call('GET', '/v1/servers', {token: kai})).json, []);
  // Put in fifty servers by others, Kai still makes one of their own: only what one owns, or has held, counts.
  const k = await idOf(s, kai);
  await s.db.execute(sql`insert into server (id, name) select lpad(g::text, 12, 'x'), 'S' from generate_series(1, 50) g`);
  await s.db.execute(sql`insert into server_member (server_id, user_id) select lpad(g::text, 12, 'x'), ${k} from generate_series(1, 50) g`);
  assert.equal((await s.call('POST', '/v1/servers', {token: kai, body: {name: 'Mine', address: 'kaimine'}})).status, 201);
  // Owning fifty (and one) is the end of it.
  await s.db.execute(sql`update server_member set owner = true where user_id = ${k}`);
  const full = await s.call('POST', '/v1/servers', {token: kai, body: {name: 'More', address: 'kaimore'}});
  assert.deepEqual([full.status, full.json.error], [429, 'Server limit reached']);
});

/** A server of Ren's with Mio and Sora in it, its first board taking guests; Kai is signed in but not in it. */
async function guestsBoard(s: Service) {
  const ren = await s.start('Ren'), mio = await s.start('Mio'), sora = await s.start('Sora'), kai = await s.start('Kai');
  await named(s, [ren, 'ren'], [mio, 'mio'], [sora, 'sora'], [kai, 'kai']);
  const made = await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip'}});
  const sid = made.json.id as string, bid = (made.json.boards as {id: string}[])[0].id;
  for (const [t, a] of [[mio, 'mio'], [sora, 'sora']]) {
    await accept(s, ren, `${a}@length3.test`);
    await accept(s, t, 'ren@length3.test');
    assert.equal((await s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: `${a}@length3.test`}})).status, 201);
  }
  // Taking guests opens a board: guests write only where anyone reads.
  assert.equal((await s.call('PATCH', `/v1/boards/${bid}`, {token: ren, body: {guests: true}})).json.open, true);
  const invite = (t: string, body?: unknown, b = bid) => s.call('POST', `/v1/boards/${b}/invites`, {token: t, body: body ?? {}});
  const come = (code: unknown, name: string, b = bid) => s.call('POST', `/v1/open/${b}/guest`, {body: {invite: code, name}});
  const say = (token: string, body: string, b = bid) => s.call('POST', `/v1/open/${b}/posts`, {body: {body}, headers: {'X-Guest': token}});
  return {ren, mio, sora, kai, sid, bid, invite, come, say};
}

test('Guests: an invitation one of its people hands out is the whole proof; it lets in so many, for so long, and is refused alike when wrong, used up, revoked or run out', async () => {
  const s = await service();
  const {ren, mio, sora, kai, sid, bid, invite, come} = await guestsBoard(s);
  const other = (await s.call('POST', `/v1/servers/${sid}/boards`, {token: ren, body: {name: 'food'}})).json.id as string;
  await s.call('PATCH', `/v1/boards/${other}`, {token: ren, body: {guests: true}});
  // Only its people invite, and only its people see who is invited.
  assert.equal((await invite(kai)).status, 404);
  assert.equal((await s.call('GET', `/v1/boards/${bid}/guests`, {token: kai})).status, 404);
  assert.equal((await s.call('POST', `/v1/boards/${bid}/invites`)).status, 401);
  for (const bad of [{uses: 21}, {uses: 0}, {days: 31}, {days: 0}, {uses: 'x'}, {uses: 1.5}]) assert.equal((await invite(mio, bad)).status, 400, JSON.stringify(bad));
  const one = await invite(mio);
  assert.deepEqual([one.status, one.json.uses], [201, 1]);
  assert.match(one.json.invite as string, /^[0-9a-f]{32}$/);
  assert.ok(Math.abs((one.json.until as number) - (Date.now() + 7 * 86_400_000)) < 60_000);
  // The Remote keeps only its digest: its own copy opens nothing.
  const kept = (await s.db.execute(sql`select digest from board_invite`)).rows as {digest: string}[];
  assert.ok(kept.length === 1 && kept[0].digest !== one.json.invite && !kept[0].digest.includes(one.json.invite as string));
  assert.equal((await come(kept[0].digest, 'Aki')).status, 403);
  // Wrong, malformed, or for another board: the same refusal, and nothing is spent.
  const refused = [403, 'Invite link invalid for this board'];
  for (const code of ['0'.repeat(32), 'nonsense', 42, null]) assert.deepEqual([(await come(code, 'Aki')).status, (await come(code, 'Aki')).json.error], refused);
  assert.deepEqual([(await come(one.json.invite, 'Aki', other)).status], [403]);
  // A name is the guest's own, but never one of its people's (nor the server's), never an address, never hidden marks.
  for (const name of ['ren', 'MIO', 'Trip']) assert.deepEqual([(await come(one.json.invite, name)).status, (await come(one.json.invite, name)).json.error], [409, 'Name already taken in this space'], name);
  for (const name of ['', '   ', 'aki@example.org', 'x'.repeat(33), '‮evil', 'a​b', 'tab\u0007']) assert.equal((await come(one.json.invite, name)).status, 400, JSON.stringify(name));
  // None of that spent its one use; then it lets one person in, once.
  const aki = await come(one.json.invite, '  Aki  ');
  assert.deepEqual([aki.status, aki.json.as], [200, 'Aki']);
  assert.match(aki.json.token as string, /^[0-9a-f]{64}$/);
  assert.deepEqual([(await come(one.json.invite, 'Bo')).status, (await come(one.json.invite, 'Bo')).json.error], refused);
  // Who one is here, by the token; on another board it is nobody.
  assert.deepEqual((await s.call('GET', `/v1/open/${bid}/guest`, {headers: {'X-Guest': aki.json.token as string}})).json, {id: aki.json.id, as: 'Aki'});
  assert.equal((await s.call('GET', `/v1/open/${other}/guest`, {headers: {'X-Guest': aki.json.token as string}})).status, 403);
  assert.equal((await s.call('POST', `/v1/open/${other}/posts`, {body: {body: 'hi'}, headers: {'X-Guest': aki.json.token as string}})).status, 403);
  // A guest without a token is refused as a guest (403), not as a session the Remote does not know (401).
  assert.equal((await s.call('POST', `/v1/open/${bid}/posts`, {body: {body: 'hi'}})).status, 403);

  // For a few people: each a name of their own, so many and no more.
  const few = await invite(sora, {uses: 2, days: 1});
  assert.equal((await come(few.json.invite, 'aki')).status, 409);
  assert.equal((await come(few.json.invite, 'Bo')).status, 200);
  assert.equal((await come(few.json.invite, 'Cy')).status, 200);
  assert.equal((await come(few.json.invite, 'Dee')).status, 403);
  // Run out: refused alike.
  const late = await invite(mio);
  await s.db.execute(sql`update board_invite set until = now() - interval '1 second' where id = ${late.json.id as string}`);
  assert.equal((await come(late.json.invite, 'Eve')).status, 403);

  // Every one of its people sees what is out and who is in; each may revoke their own, the owner any.
  const kept2 = await invite(mio), mine2 = await invite(sora);
  type Seen = {invites: {id: string; by: string; uses: number; mine: boolean; mayRevoke: boolean}[]; guests: {id: string; name: string; by: string; mayRemove: boolean}[]};
  const seen = (t: string) => s.call('GET', `/v1/boards/${bid}/guests`, {token: t}).then((r) => r.json as unknown as Seen);
  const bySora = await seen(sora);
  assert.deepEqual(bySora.invites.map((x) => [x.by, x.mine, x.mayRevoke]), [['mio@length3.test', false, false], ['sora@length3.test', true, true]]);
  assert.deepEqual(bySora.guests.map((x) => [x.name, x.by, x.mayRemove]), [['Aki', 'mio@length3.test', false], ['Bo', 'sora@length3.test', true], ['Cy', 'sora@length3.test', true]]);
  assert.ok((await seen(ren)).invites.every((x) => x.mayRevoke) && (await seen(ren)).guests.every((x) => x.mayRemove));
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/invites/${kept2.json.id}`, {token: sora})).status, 404);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/invites/${kept2.json.id}`, {token: kai})).status, 404);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/invites/${kept2.json.id}`, {token: ren})).status, 204);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/invites/${mine2.json.id}`, {token: sora})).status, 204);
  for (const x of [kept2, mine2]) assert.deepEqual([(await come(x.json.invite, 'Fay')).status], [403]);
  assert.deepEqual((await seen(mio)).invites, []);

  // A board has so many out at once.
  for (let i = 0; i < 20; i++) assert.equal((await invite(mio)).status, 201);
  const more = await invite(sora);
  assert.deepEqual([more.status, more.json.error], [429, 'Invite limit reached; revoke an active invite first']);
  // Someone who leaves the server takes the invitations they made with them.
  assert.equal((await s.call('DELETE', `/v1/servers/${sid}/people/mio@length3.test`, {token: mio})).status, 204);
  assert.equal(await count(s, sql`select count(*)::int as n from board_invite where board_id = ${bid} and uses > 0`), 0);
});

test('Guests: shown as guests, held to so many posts an hour each and on a board; removed with their posts; ended with the board taking them', async () => {
  const s = await service();
  const {ren, mio, sora, bid, invite, come, say} = await guestsBoard(s);
  const many = await invite(mio, {uses: 20});
  const aki = (await come(many.json.invite, 'Aki')).json.token as string, bo = (await come(many.json.invite, 'Bo')).json.token as string;
  // Shown as a guest's, to anyone and in what is taken home.
  assert.equal((await say(aki, 'hello from outside')).status, 201);
  const open = (await s.call('GET', `/v1/open/${bid}/posts`)).json as unknown as {posts: {by: string; guest?: boolean; body: string}[]};
  assert.deepEqual(open.posts.map((p) => [p.by, p.guest]), [['Aki', true]]);
  assert.match((await s.call('GET', `/v1/open/${bid}/archive`)).text, /Aki \(guest\): hello from outside/);
  // A guest: twenty posts an hour.
  for (let i = 1; i < 20; i++) assert.equal((await say(aki, `post ${i}`)).status, 201);
  assert.deepEqual([(await say(aki, 'one more')).status, (await say(aki, 'one more')).json.error], [429, 'Hourly post limit reached']);
  // A board's guests together: a hundred an hour, whoever they are (guests gone still count); its people write on.
  const hour = Date.now() - 60_000;
  for (let i = 0; i < 80; i++) await s.db.insert(schema.talk).values({id: hour.toString(36).padStart(9, '0') + i.toString(36).padStart(8, '0'), boardId: bid, by: 'Gone', body: 'x'});
  const full = await say(bo, 'and me?');
  assert.deepEqual([full.status, full.json.error], [429, 'Hourly guest posting limit reached']);
  assert.equal((await s.call('POST', `/v1/boards/${bid}/posts`, {token: sora, body: {body: 'we still can'}})).status, 201);
  await s.db.execute(sql`delete from board_post where by = 'Gone'`);
  assert.equal((await say(bo, 'and me?')).status, 201);
  // Removed by whoever invited them or the owner, not by another of its people: their posts go with them.
  const gs = ((await s.call('GET', `/v1/boards/${bid}/guests`, {token: mio})).json as unknown as {guests: {id: string; name: string}[]}).guests;
  const akiId = gs.find((g) => g.name === 'Aki')!.id, boId = gs.find((g) => g.name === 'Bo')!.id;
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/guests/${akiId}`, {token: sora})).status, 404);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/guests/${akiId}`, {token: mio})).status, 204);
  assert.equal((await say(aki, 'back?')).status, 403);
  assert.equal((await s.call('GET', `/v1/open/${bid}/guest`, {headers: {'X-Guest': aki}})).status, 403);
  const left = ((await s.call('GET', `/v1/open/${bid}/posts?limit=100`)).json as unknown as {posts: {by: string}[]}).posts;
  assert.deepEqual([...new Set(left.map((p) => p.by))].sort(), ['Bo', 'sora@length3.test']);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/guests/${boId}`, {token: ren})).status, 204);
  assert.equal((await say(bo, 'back?')).status, 403);
  // No longer taking guests ends every invitation and guest: taking them again lets nobody back by an old link.
  const cy = (await come(many.json.invite, 'Cy')).json.token as string;
  assert.deepEqual((await s.call('PATCH', `/v1/boards/${bid}`, {token: ren, body: {guests: false}})).json.guests, false);
  assert.equal((await say(cy, 'still here?')).status, 404);
  assert.equal((await invite(mio)).status, 409);
  await s.call('PATCH', `/v1/boards/${bid}`, {token: ren, body: {guests: true}});
  assert.equal((await come(many.json.invite, 'Dee')).status, 403);
  assert.equal((await say(cy, 'still here?')).status, 403);
  // The sweep lets go of a guest whose lease ran out (their posts stay, a guest's), and of invitations used up or run out.
  const again = await invite(mio, {uses: 1}), lapsing = await invite(mio);
  const dee = (await come(again.json.invite, 'Dee')).json.token as string;
  assert.equal((await say(dee, 'last words')).status, 201);
  await s.db.execute(sql`update board_guest set token_until = now() - interval '1 second'`);
  await s.db.execute(sql`update board_invite set until = now() - interval '1 second' where id = ${lapsing.json.id as string}`);
  const gone = await sweep(s.db, s.bucket);
  assert.deepEqual([gone.guest, gone.invite], [1, 2]);
  const last = ((await s.call('GET', `/v1/open/${bid}/posts?limit=1`)).json as unknown as {posts: {by: string; guest?: boolean}[]}).posts;
  assert.deepEqual(last.map((p) => [p.by, p.guest]), [['Dee', true]]);
});

test('Names: an account keeps five, those it let go among them; a few servers a day; a server its maker leaves with nobody else in it is held a day', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio');
  // Their username, given at sign-up, is the first of the five.
  for (const n of ['r1', 'r2', 'r3', 'r4']) assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: ren, body: {name: n}})).status, 201);
  // Let go, a name is still held for Ren, and still counts: no sixth by letting go of one.
  await s.call('DELETE', '/v1/inbox/addresses/r4@length3.test', {token: ren});
  const sixth = await s.call('POST', '/v1/inbox/addresses', {token: ren, body: {name: 'r6'}});
  assert.deepEqual([sixth.status, sixth.json.error], [409, 'Username limit reached']);
  assert.equal((await s.call('POST', '/v1/inbox/addresses', {token: ren, body: {name: 'r4'}})).status, 201);
  // Ten servers a day.
  await named(s, [mio, 'mio']);
  const ids: string[] = [];
  for (let i = 0; i < 10; i++) ids.push((await s.call('POST', '/v1/servers', {token: mio, body: {name: `S${i}`, address: `mios${i}`}})).json.id as string);
  const eleventh = await s.call('POST', '/v1/servers', {token: mio, body: {name: 'S10', address: 'mios10'}});
  assert.deepEqual([eleventh.status, eleventh.json.error], [429, 'Daily server creation limit reached']);
  // Made and left with nobody else in it: held a day, not thirty.
  assert.equal((await s.call('DELETE', `/v1/servers/${ids[0]}/people/mio@length3.test`, {token: mio})).status, 204);
  const held = ((await s.call('GET', '/v1/servers?gone=1', {token: mio})).json as unknown as {id: string; until: number}[]).find((x) => x.id === ids[0])!;
  assert.ok(Math.abs(held.until - Date.now() - 86_400_000) < 60_000, String(held.until - Date.now()));
  assert.equal((await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Taken', address: 'mios0'}})).status, 409);
  // A day on, its name is anyone's.
  await s.db.execute(sql`update address set released_at = released_at - interval '1 day 1 minute' where server_id = ${ids[0]}`);
  assert.equal((await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Mine now', address: 'mios0'}})).status, 201);
});

test('Storage: settings, repos, lines and reviews are capped, trees count toward the room, and uploads at once cannot pass it together', async () => {
  const quota = 100_000;
  const s = await service({}, {quota});
  const t = await s.start('Ren');
  const me = await idOf(s, t);
  // Eight settings at most.
  for (const k of ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']) assert.equal((await s.call('PUT', `/v1/home/${k}`, {token: t, body: {value: 'x', version: 0}})).status, 200);
  assert.deepEqual((await s.call('PUT', '/v1/home/i', {token: t, body: {value: 'x', version: 0}})).json.error, 'Too many configuration settings');
  assert.equal((await s.call('PUT', '/v1/home/a', {token: t, body: {value: 'y', version: 1}})).status, 200);
  const one = await upload(s, t, enc.encode('x'));
  assert.equal((await s.call('PATCH', '/v1/repos/small/draft', {token: t, body: {version: 0, set: {'a.txt': one.sha}, remove: []}})).status, 200);
  // Two hundred repos, a hundred pieces of work on one, fifty reviews of a change.
  await s.db.execute(sql`insert into repo (user_id, name) select ${me}, 'r' || g from generate_series(1, 199) g`);
  assert.deepEqual((await s.call('PATCH', '/v1/repos/more/draft', {token: t, body: {version: 0, set: {}, remove: []}})).json.error, 'Repository limit reached');
  const small = sql`(select id from repo where user_id = ${me} and name = 'small')`;
  await s.db.execute(sql`insert into line (repo_id, user_id, name) select ${small}, ${me}, 'l' || g from generate_series(1, 100) g`);
  assert.deepEqual((await s.call('POST', '/v1/repos/small/lines', {token: t, body: {issue: 'issue/new.md'}})).json.error, 'Too many open tasks in this repo');
  const [c1, c2] = ['00000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-000000000002'], h = 'a'.repeat(64);
  await s.db.execute(sql`insert into cut (repo_id, id, user_id, tree, title) values (${small}, ${h}, ${me}, '{}', 'x')`);
  await s.db.execute(sql`insert into change (id, repo_id, user_id, line, title, head) values (${c1}, ${small}, ${me}, 'l1', 'x', ${h}), (${c2}, ${small}, ${me}, 'l2', 'x', ${h})`);
  const review = (id: string, marks: string[]) => s.call('POST', `/v1/repos/small/changes/${id}/reviews`, {token: t, body: {version: 1, verdict: 'comment', marks}});
  // A review marks as many lines as fit: two hundred, saying 32 KiB in all.
  const marked = await review(c1, Array.from({length: 1000}, (_, i) => `${'p'.repeat(190)}:${i}`));
  const marks = (marked.json.reviews as {marks: string[]}[])[0].marks;
  assert.ok(marked.status === 201 && marks.length > 0 && marks.length <= 200 && marks.join('').length <= 32 * 1024, String(marks.length));
  await s.db.execute(sql`insert into review (change_id, user_id, version, verdict, by) select ${c2}, ${me}, 1, 'comment', '' from generate_series(1, 50)`);
  assert.deepEqual((await review(c2, [])).json.error, 'Review limit reached for this Change');
  // A tree of long paths to one small file counts as what it takes: refused when it would not fit.
  const set = Object.fromEntries(Array.from({length: 700}, (_, i) => [`${'d'.repeat(150)}/${i}.txt`, one.sha]));
  const big = await s.call('PATCH', '/v1/repos/small/draft', {token: t, body: {version: 1, set, remove: []}});
  assert.deepEqual([big.status, big.json.error], [507, 'Remote storage full for this account']);
  // Eight uploads at once into the room that is left: those that fit, and no more.
  const sent = await Promise.all(Array.from({length: 8}, (_, i) => upload(s, t, new Uint8Array(30_000).fill(i + 1))));
  const took = sent.filter((r) => r.status === 201).length;
  const blobs = await count(s, sql`select coalesce(sum(bytes), 0)::int as n from blob`);
  assert.ok(took >= 1 && took < 8 && sent.every((r) => r.status === 201 || r.status === 507) && blobs <= quota, `${took} ${blobs}`);
});

test('Requests: a write on the cookie alone is taken only from the app\'s pages, and a body is JSON only when sent as JSON', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const post = (headers: Record<string, string>) => s.app.request(`${BASE}/v1/inbox/addresses`, {method: 'POST', headers, body: JSON.stringify({name: 'ren'})});
  const cookie = s.sessions.get(t)!;
  // A page elsewhere posts a form-like body with the browser's cookie: refused.
  assert.equal((await post({Cookie: cookie, Origin: 'http://evil.test', 'Content-Type': 'text/plain'})).status, 403);
  assert.equal((await post({Cookie: cookie, 'Content-Type': 'application/json'})).status, 403);
  // From the app's own page, text is still not JSON; JSON is.
  assert.equal((await post({Cookie: cookie, Origin: APP, 'Content-Type': 'text/plain'})).status, 400);
  assert.equal((await post({Cookie: cookie, Origin: APP, 'Content-Type': 'application/json'})).status, 201);
  // The bearer token is never sent by a page elsewhere: it is enough by itself.
  assert.equal((await s.app.request(`${BASE}/v1/repos`, {headers: {Authorization: `Bearer ${t}`}})).status, 200);
});

test('Requests: a body is read no further than its route takes, however it is sent, before anyone is asked who they are', async () => {
  const key = 'k'.repeat(40);
  const s = await service({}, {enter: {as: 'banana000000', key}});
  const streamed = (bytes: Uint8Array) => new ReadableStream<Uint8Array>({start(c) { c.enqueue(bytes); c.close(); }});
  const send = (method: string, path: string, bytes: Uint8Array, headers: Record<string, string> = {}) =>
    s.app.request(`${BASE}${path}`, {method, headers: {Origin: APP, 'Content-Type': 'application/json', ...headers}, body: streamed(bytes), duplex: 'half'} as RequestInit);
  // Anyone's: a key of megabytes is refused unread, said to be that long or sent without saying, and no try is counted for it.
  const big = enc.encode(JSON.stringify({key: 'k'.repeat(2 << 20)}));
  assert.equal((await send('POST', '/v1/enter', big, {'Content-Length': String(big.length)})).status, 413);
  assert.equal((await send('POST', '/v1/enter', big)).status, 413);
  assert.equal(await count(s, sql`select count(*)::int as n from throttle`), 0);
  const t = bearerOf((await s.call('POST', '/v1/enter', {body: {key}})).headers.getSetCookie())!;
  // A file is as large as a file may be, and no larger; a draft's diff larger than any other body is still read.
  const auth = {Authorization: `Bearer ${t}`};
  assert.equal((await send('PUT', `/v1/blobs/${'0'.repeat(64)}`, new Uint8Array((16 << 20) + 1), {...auth, 'Content-Type': 'application/octet-stream'})).status, 413);
  const one = await upload(s, t, enc.encode('x'));
  const set = Object.fromEntries(Array.from({length: 1500}, (_, i) => [`${'d'.repeat(900)}/${i}.txt`, one.sha]));
  const diff = enc.encode(JSON.stringify({version: 0, set, remove: []}));
  assert.ok(diff.length > 1 << 20);
  assert.equal((await send('PATCH', '/v1/repos/r/draft', diff, auth)).status, 200);
  assert.equal((await send('POST', '/v1/inbox/messages', diff, auth)).status, 413);
});

test('A repo named on answers only that it is off; a range that ends before it starts is refused; what moved is one small read', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const moved = async () => (await s.call('GET', '/v1/moved', {token: t})).json as unknown as {repos: string; home: Record<string, number>};
  const first = await moved();
  assert.deepEqual([first.home, (await moved()).repos], [{}, first.repos]);
  for (const n of ['on', 'other']) await s.call('PATCH', `/v1/repos/${n}/draft`, {token: t, body: {version: 0, set: {'a.txt': null}, remove: []}});
  const two = await moved();
  assert.notEqual(two.repos, first.repos);
  await s.call('PUT', '/v1/home/todo', {token: t, body: {value: '[]', version: 0}});
  assert.deepEqual([(await moved()).repos, (await moved()).home], [two.repos, {todo: 1}]);
  // Off: every path of the repo says so, whatever its name; on again, it answers.
  await s.db.update(schema.repo).set({offAt: new Date()});
  assert.notEqual((await moved()).repos, two.repos);
  for (const n of ['on', 'other']) assert.equal((await s.call('GET', `/v1/repos/${n}`, {token: t})).status, 410, n);
  assert.equal((await s.call('GET', '/v1/repos/on/log', {token: t})).status, 410);
  assert.equal((await s.call('POST', '/v1/repos/on/on', {token: t})).status, 200);
  assert.equal((await s.call('GET', '/v1/repos/on', {token: t})).status, 200);
  // A refused commit leaves no commit behind.
  const before = await count(s, sql`select count(*)::int as n from cut`);
  assert.equal((await s.call('POST', '/v1/repos/on/cuts', {token: t, body: {version: 1, parent: 'f'.repeat(64), title: 'x'}})).status, 409);
  assert.equal(await count(s, sql`select count(*)::int as n from cut`), before);
  // A release bundle: a range that ends before it starts asks for nothing there is.
  const sha = 'a'.repeat(64);
  await released(s, 'release/9.9.9/os-length3-linux-9.9.9-x86_64.tar.zst', sha, new Uint8Array(100).map((_, i) => i));
  const backwards = await s.call('GET', `/v1/os/${sha}`, {headers: {Range: 'bytes=50-10'}});
  assert.deepEqual([backwards.status, backwards.headers.get('Content-Range')], [416, 'bytes */100']);
  const part = await s.app.request(`${BASE}/v1/os/${sha}`, {headers: {Range: 'bytes=10-19'}});
  assert.deepEqual([part.status, part.headers.get('Content-Range'), [...new Uint8Array(await part.arrayBuffer())]], [206, 'bytes 10-19/100', [10, 11, 12, 13, 14, 15, 16, 17, 18, 19]]);
  const head = await s.app.request(`${BASE}/v1/os/${sha}`, {method: 'HEAD'});
  assert.deepEqual([head.status, head.headers.get('Content-Length')], [200, '100']);
});

test('a release is public: its root by digest and the desktop app by its pinned name, whole, by range or HEAD; nothing else, and no listing', async () => {
  const s = await service();
  const sha = 'b'.repeat(64);
  // Where the deploy puts a release: one folder a version, under names that say what each file is (releases.ts).
  const version = Object.keys(desktopPins)[0];
  await released(s, `release/${version}/os-length3-linux-${version}-x86_64.tar.zst`, sha, new Uint8Array(100).map((_, i) => i));
  // The one version pinned (a release pins only itself: why/build/pin-desktop.ts).
  const pinned = (desktopPins as Record<string, {deb: {file: string; sha256: string}; appimage: {file: string}}>)[version];
  const deb = pinned.deb.file, appimage = pinned.appimage.file;
  // With no budget (development), the desktop app is served at its pinned name whether the deploy recorded it or not.
  await s.bucket.put(`release/${version}/${deb}`, new Uint8Array(50).map((_, i) => 200 - i));
  const get = (path: string, headers: Record<string, string> = {}, method = 'GET') => s.app.request(`${BASE}${path}`, {method, headers});
  const body = async (r: Response) => [...new Uint8Array(await r.arrayBuffer())];

  // Whole, to anyone (no session), with what a download needs.
  const whole = await get(`/v1/desktop/${deb}`);
  assert.equal(whole.status, 200);
  assert.deepEqual(Object.fromEntries(['content-type', 'content-length', 'accept-ranges', 'etag', 'content-disposition'].map((k) => [k, whole.headers.get(k)])), {
    'content-type': 'application/vnd.debian.binary-package', 'content-length': '50', 'accept-ranges': 'bytes',
    etag: `"${pinned.deb.sha256}"`, 'content-disposition': `attachment; filename="${deb}"`});
  assert.equal((await body(whole)).length, 50);
  const root = await get(`/v1/os/${sha}`);
  assert.deepEqual([root.status, root.headers.get('content-type'), root.headers.get('content-disposition'), (await body(root)).length],
    [200, 'application/octet-stream', null, 100]);
  // Never changed under its name: any cache keeps it, as long as it likes; what the Remote says of anything else is kept by none.
  for (const r of [whole, root]) assert.equal(r.headers.get('cache-control'), 'public, max-age=31536000, immutable');
  assert.equal((await get('/v1/about')).headers.get('cache-control'), 'no-store');

  // A range: from a byte to a byte, from a byte to the end, an end past the end; each says which bytes of how many.
  for (const [path, range, status, contentRange, bytes] of [
    [`/v1/desktop/${deb}`, 'bytes=10-12', 206, 'bytes 10-12/50', [190, 189, 188]],
    [`/v1/desktop/${deb}`, 'bytes=48-', 206, 'bytes 48-49/50', [152, 151]],
    [`/v1/desktop/${deb}`, 'bytes=49-900', 206, 'bytes 49-49/50', [151]],
    [`/v1/os/${sha}`, 'bytes=98-', 206, 'bytes 98-99/100', [98, 99]],
  ] as const) {
    const r = await get(path, {Range: range});
    assert.deepEqual([r.status, r.headers.get('content-range'), r.headers.get('content-length'), await body(r)], [status, contentRange, String(bytes.length), bytes], `${path} ${range}`);
  }
  // Nothing there to give: past the end, or backwards.
  for (const range of ['bytes=50-', 'bytes=60-70', 'bytes=20-10']) {
    const r = await get(`/v1/desktop/${deb}`, {Range: range});
    assert.deepEqual([r.status, r.headers.get('content-range')], [416, 'bytes */50'], range);
  }
  // HEAD: how much there is, and nothing of it.
  const head = await get(`/v1/desktop/${deb}`, {}, 'HEAD');
  assert.deepEqual([head.status, head.headers.get('content-length'), head.headers.get('content-type'), (await body(head)).length], [200, '50', 'application/vnd.debian.binary-package', 0]);
  const headPart = await get(`/v1/os/${sha}`, {Range: 'bytes=0-0'}, 'HEAD');
  assert.deepEqual([headPart.status, headPart.headers.get('content-range'), headPart.headers.get('content-length')], [206, 'bytes 0-0/100', '1']);

  // Missing: a pinned file the bucket has not got yet, a name nobody pinned (even one the bucket holds and the deploy
  // recorded), a digest nobody put, and the desktop app's own digest (a root is asked for by its digest, the app by its name).
  await released(s, `release/${version}/other.deb`, 'e'.repeat(64), new Uint8Array(3));
  for (const path of [`/v1/desktop/${appimage}`, '/v1/desktop/other.deb', `/v1/desktop/..%2F..%2Frelease%2F${version}%2F${deb}`, `/v1/os/${'c'.repeat(64)}`,
    `/v1/os/${'e'.repeat(64)}`, '/v1/os/not-a-digest']) {
    assert.equal((await get(path)).status, 404, path);
    assert.equal((await get(path, {}, 'HEAD')).status, 404, `HEAD ${path}`);
  }
  // No listing: the folders answer nothing, and nothing they say names a file.
  for (const path of ['/v1/desktop', '/v1/desktop/', '/v1/os', '/v1/os/']) {
    const r = await get(path);
    const text = await r.text();
    assert.ok(r.status === 404 || r.status === 401, `${path}: ${r.status}`);
    assert.ok(!text.includes(deb) && !text.includes(sha), path);
  }
});

test('Discard: an off repo goes for good now, asked as off is; its name is remembered, so a copy that was in step cannot bring it back, and one made anew can', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const me = await idOf(s, t);
  await named(s, [t, 'ren']);
  const readme = (await upload(s, t, enc.encode('# r\n'))).sha, issue = (await upload(s, t, enc.encode('Fix：x\n'))).sha, fix = (await upload(s, t, enc.encode('fixed\n'))).sha;
  // A repo with all a repo has: commits, a line of work with its change, a share in a server and a public name.
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 0, set: {'README.md': readme, 'issue/001.md': issue}, remove: []}});
  await s.call('POST', '/v1/repos/r/cuts', {token: t, body: {version: 1, parent: null, title: 'start'}});
  await s.call('POST', '/v1/repos/r/lines', {token: t, body: {issue: 'issue/001.md'}});
  await s.call('PATCH', '/v1/repos/r/draft?line=001', {token: t, body: {version: 1, set: {'fix.c': fix}, remove: []}});
  const work = (await s.call('POST', '/v1/repos/r/cuts?line=001', {token: t, body: {version: 2, parent: (await s.call('GET', '/v1/repos/r?line=001', {token: t})).json.head, title: 'fix'}})).json.id as string;
  await s.call('POST', '/v1/repos/r/lines/001/push', {token: t, body: {head: work}});
  assert.equal((await s.call('POST', '/v1/repos/r/changes', {token: t, body: {line: '001', title: 'fix'}})).status, 201);
  const sid = (await s.call('POST', '/v1/servers', {token: t, body: {name: 'Trip'}})).json.id as string;
  assert.equal((await s.call('POST', `/v1/servers/${sid}/repos`, {token: t, body: {repo: 'r'}})).status, 201);
  assert.equal((await s.call('PUT', '/v1/repos/r/seen', {token: t, body: {seen: 'everyone', as: 'me'}})).status, 200);
  await s.call('PATCH', '/v1/repos/keep/draft', {token: t, body: {version: 0, set: {'README.md': readme}, remove: []}});
  const of = async (table: string) => count(s, table === 'repo' || table === 'repo_gone'
    ? sql`select count(*)::int as n from ${sql.identifier(table)} where user_id = ${me} and name = 'r'`
    : sql`select count(*)::int as n from ${sql.identifier(table)} x join repo r on r.id = x.repo_id where r.user_id = ${me} and r.name = 'r'`);
  const tables = ['repo', 'line', 'cut', 'change', 'repo_share', 'repo_public'];
  assert.deepEqual(await Promise.all(tables.map(of)), [1, 2, 2, 1, 1, 1]);

  // Asked as off is: a passkey just now and the repo's name; and only of a repo that is off.
  const discard = (body: unknown = {repo: 'r'}, name = 'r') => s.call('POST', `/v1/repos/${name}/discard`, {token: t, body});
  assert.deepEqual([(await discard()).status, (await discard()).json.error], [403, 'Authenticate with passkey.']);
  const session = ((await s.call('GET', '/api/auth/get-session', {token: t})).json as unknown as {session: {id: string}}).session.id;
  await s.db.insert(schema.guard).values({userId: me, proofSession: session, proofAt: new Date()})
    .onConflictDoUpdate({target: schema.guard.userId, set: {proofSession: session, proofAt: new Date()}});
  assert.deepEqual([(await discard({repo: 'keep'})).status, (await discard({repo: 'keep'})).json.error], [403, 'Name does not match.']);
  const onStill = await discard();
  assert.deepEqual([onStill.status, onStill.json.error], [409, 'Disable it first.']);
  assert.deepEqual(await Promise.all(tables.map(of)), [1, 2, 2, 1, 1, 1]);
  assert.equal((await discard({repo: 'nope'}, 'nope')).status, 404);

  // Off, then discarded: all of it goes in one step, and its name is remembered as gone.
  assert.equal((await s.call('POST', '/v1/repos/r/off', {token: t, body: {repo: 'r'}})).status, 200);
  const moved = async () => (await s.call('GET', '/v1/moved', {token: t})).json.repos as string;
  const before = await moved();
  const done = await discard();
  assert.deepEqual([done.status, done.json], [200, {name: 'r', discarded: true}]);
  assert.deepEqual(await Promise.all(tables.map(of)), [0, 0, 0, 0, 0, 0]);
  assert.equal(await of('repo_gone'), 1);
  const gone = (await s.call('GET', '/v1/repos/gone', {token: t})).json as unknown as {name: string; at: number}[];
  assert.ok(gone.length === 1 && gone[0].name === 'r' && Math.abs(gone[0].at - Date.now()) < 60_000, JSON.stringify(gone));
  assert.notEqual(await moved(), before);
  assert.deepEqual(((await s.call('GET', '/v1/repos', {token: t})).json as unknown as {name: string}[]).map((r) => r.name), ['keep']);
  assert.equal((await s.call('GET', '/v1/seen/ren@length3.test/r')).status, 404);
  // Asked again: it is not there to discard.
  assert.equal((await discard()).status, 404);

  // A copy that was in step with it is told it went, whatever it sends, on any line.
  const read = await s.call('GET', '/v1/repos/r', {token: t});
  assert.deepEqual([read.status, read.json.gone], [404, gone[0].at]);
  const resent = await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 0, set: {'README.md': readme}, remove: []}});
  assert.deepEqual([resent.status, resent.json], [410, {error: 'This repo was permanently deleted on Remote.', gone: gone[0].at}]);
  assert.equal((await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 2, set: {}, remove: []}})).status, 410);
  assert.equal((await s.call('PATCH', '/v1/repos/r/draft?line=001&anew=1', {token: t, body: {version: 1, set: {}, remove: []}})).status, 410);
  assert.deepEqual(((await s.call('GET', '/v1/repos', {token: t})).json as unknown as unknown[]).length, 1);
  // One that never was is made anew under the name, and the name is no longer gone.
  const stamp = await moved();
  const anew = await s.call('PATCH', '/v1/repos/r/draft?anew=1', {token: t, body: {version: 0, set: {'README.md': readme}, remove: []}});
  assert.deepEqual([anew.status, anew.json], [200, {version: 1}]);
  assert.deepEqual([(await s.call('GET', '/v1/repos/gone', {token: t})).json, await of('repo_gone')], [[], 0]);
  assert.notEqual(await moved(), stamp);
  assert.deepEqual(((await s.call('GET', '/v1/repos/r', {token: t})).json as unknown as {draft: object}).draft, {'README.md': readme});
  // `gone` is the Remote's own word: no repo is made under it.
  const word = await s.call('PATCH', '/v1/repos/gone/draft', {token: t, body: {version: 0, set: {}, remove: []}});
  assert.deepEqual([word.status, word.json.error], [400, 'Repo name cannot be "gone"']);
});

test('The sweep remembers a repo it let go as gone, for 90 days', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const draft = (query = '') => s.call('PATCH', `/v1/repos/old/draft${query}`, {token: t, body: {version: 0, set: {'a.txt': null}, remove: []}});
  assert.equal((await draft()).status, 200);
  await s.db.update(schema.repo).set({offAt: new Date(Date.now() - 31 * 86_400_000)});
  const went = await sweep(s.db, s.bucket);
  assert.equal(went.repo, 1);
  const gone = (await s.call('GET', '/v1/repos/gone', {token: t})).json as unknown as {name: string; at: number}[];
  assert.deepEqual(gone.map((g) => g.name), ['old']);
  assert.equal((await draft()).status, 410);
  // Ninety days on, it is forgotten: read as not gone at once, swept the next day.
  await s.db.execute(sql`update repo_gone set at = now() - interval '91 days'`);
  assert.deepEqual((await s.call('GET', '/v1/repos/gone', {token: t})).json, []);
  assert.equal((await sweep(s.db, s.bucket)).remembered, 1);
  assert.equal(await count(s, sql`select count(*)::int as n from repo_gone`), 0);
  assert.equal((await draft()).status, 200);
});

test('A board item taken off is not brought back by a late change; closing a board ends its guests', async () => {
  const s = await service();
  const ren = await s.start('Ren');
  await named(s, [ren, 'ren']);
  const bid = ((await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip'}})).json.boards as {id: string}[])[0].id;
  const item = (body: unknown) => s.call('PUT', `/v1/boards/${bid}/todos/a1`, {token: ren, body});
  assert.equal((await item({title: 'Ship it', place: 5, created: 1})).status, 201);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/todos/a1`, {token: ren})).status, 204);
  const late = await item({done: true});
  assert.deepEqual([late.status, late.json.error], [404, 'Item already deleted']);
  assert.deepEqual((await s.call('GET', `/v1/boards/${bid}/todos`, {token: ren})).json, []);
  // A whole item (a title and a place) is a new one.
  assert.equal((await item({title: 'Ship it again', place: 1})).status, 201);
  const set = (body: unknown) => s.call('PATCH', `/v1/boards/${bid}`, {token: ren, body}).then((r) => [r.json.open, r.json.guests]);
  assert.deepEqual(await set({guests: true}), [true, true]);
  assert.deepEqual(await set({open: false}), [false, false]);
  assert.equal((await s.call('POST', `/v1/open/${bid}/guest`, {body: {invite: '0'.repeat(32), name: 'Aki'}})).status, 404);
});

test('A username changed takes what went public under it along; the name it was holds nothing for whoever has it next', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio');
  await s.call('PATCH', '/v1/repos/hello/draft', {token: ren, body: {version: 0, set: {a: null}, remove: []}});
  assert.equal((await s.call('PUT', '/v1/repos/hello/seen', {token: ren, body: {seen: 'everyone', as: 'me'}})).json.as, 'ren@length3.test:hello');
  await named(s, [ren, 'ren-b']);
  const seen = ((await s.call('GET', '/v1/seen', {token: ren})).json as unknown as {seen: string; as: string}[])[0];
  assert.deepEqual([seen.seen, seen.as], ['everyone', 'ren-b@length3.test:hello']);
  // Held long enough, the name is Mio's, and so is ren:hello when she makes hers public.
  await s.db.execute(sql`update address set released_at = now() - interval '31 days' where address = 'ren@length3.test'`);
  await named(s, [mio, 'ren']);
  await s.call('PATCH', '/v1/repos/hello/draft', {token: mio, body: {version: 0, set: {b: null}, remove: []}});
  const mine = await s.call('PUT', '/v1/repos/hello/seen', {token: mio, body: {seen: 'everyone', as: 'me'}});
  assert.deepEqual([mine.status, mine.json.as], [200, 'ren@length3.test:hello']);
});

test('Live chat: a device takes only what came from the one it talks with, in its own session', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio'), kai = await s.start('Kai');
  await named(s, [ren, 'ren'], [mio, 'mio'], [kai, 'kai']);
  for (const [a, b] of [[ren, 'mio'], [mio, 'ren'], [ren, 'kai'], [kai, 'ren']] as const) await accept(s, a, b);
  const send = (t: string, session: string, kind: string) => s.call('POST', '/v1/inbox/signals', {token: t, body: {to: 'ren', session, kind, data: kind}});
  const take = (query: string) => s.call('POST', '/v1/inbox/signals/take', {token: ren, body: Object.fromEntries(new URLSearchParams(query))}).then((r) => (r.json as unknown as {from: string; session: string; kind: string}[]).map((x) => `${x.from} ${x.session} ${x.kind}`));
  await send(mio, 'm1', 'offer');
  await send(kai, 'k1', 'offer');
  // Two chats open: each takes its own peer's offer, and leaves the other's.
  assert.deepEqual(await take('from=mio'), ['mio@length3.test m1 offer']);
  assert.deepEqual(await take('from=kai'), ['kai@length3.test k1 offer']);
  // Two devices talking with Mio, in two sessions: each takes its own.
  await send(mio, 'a', 'answer');
  await send(mio, 'b', 'candidate');
  assert.deepEqual(await take('from=mio&session=a'), ['mio@length3.test a answer']);
  assert.deepEqual(await take('from=mio&session=b'), ['mio@length3.test b candidate']);
  assert.deepEqual(await take('from=mio&session=a'), []);
});

test('The sweep lets go of sessions, devices\' codes and verifications that ran out, and of none that still holds', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const me = await idOf(s, t);
  assert.equal((await s.call('POST', '/api/auth/device/code', {body: {client_id: 'why'}})).status, 200);
  // Written as Better Auth writes them (UTC, without a zone): one run out a minute ago of each.
  const ago = new Date(Date.now() - 60_000);
  await s.db.insert(schema.session).values({id: 'gone-session', token: 'gone-token', userId: me, expiresAt: ago, updatedAt: ago});
  await s.db.insert(schema.deviceCode).values({id: 'gone-code', deviceCode: 'gone-device', userCode: 'GONE0000', expiresAt: ago, status: 'pending'});
  await s.db.insert(schema.verification).values({id: 'gone-verification', identifier: 'x', value: 'y', expiresAt: ago});
  await s.db.insert(schema.verification).values({id: 'kept-verification', identifier: 'x', value: 'y', expiresAt: new Date(Date.now() + 60_000)});
  const gone = await sweep(s.db, s.bucket);
  assert.deepEqual([gone.session, gone.device_code, gone.verification], [1, 1, 1]);
  assert.deepEqual([await count(s, sql`select count(*)::int as n from session`), await count(s, sql`select count(*)::int as n from device_code`),
    await count(s, sql`select count(*)::int as n from verification where id = 'kept-verification'`)], [1, 1, 1]);
  assert.equal((await s.call('GET', '/v1/repos', {token: t})).status, 200);
});

test('The sweep: what was held long enough goes in one place, blobs no tree names among it, and nothing else', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio');
  const me = await idOf(s, ren), her = await idOf(s, mio);
  await named(s, [ren, 'ren'], [mio, 'mio']);
  const kept = await upload(s, ren, enc.encode('kept')), dropped = await upload(s, ren, enc.encode('dropped')), committed = await upload(s, ren, enc.encode('committed'));
  const draft = (version: number, set: Record<string, string | null>, remove: string[] = []) => s.call('PATCH', '/v1/repos/r/draft', {token: ren, body: {version, set, remove}});
  await draft(0, {'c.txt': committed.sha});
  assert.equal((await s.call('POST', '/v1/repos/r/cuts', {token: ren, body: {version: 1, parent: null, title: 'with c'}})).status, 201);
  await draft(1, {'d.txt': dropped.sha});
  await draft(2, {'k.txt': kept.sha}, ['c.txt', 'd.txt']);
  // A blob is not taken for unnamed the day it came: a diff names it after it is sent.
  assert.equal((await sweep(s.db, s.bucket)).blob, undefined);
  await s.db.execute(sql`update blob set created_at = now() - interval '2 days'`);
  await s.call('POST', '/v1/inbox/messages', {token: ren, body: {to: 'mio', body: 'old and read'}});
  await s.call('POST', '/v1/inbox/messages', {token: ren, body: {to: 'mio', body: 'old and unread'}});
  await s.db.execute(sql`update message set created_at = now() - interval '91 days', read_at = case when body = 'old and read' then now() end`);
  const gone = await sweep(s.db, s.bucket);
  assert.equal(gone.blob, 1);
  const has = async (sha: string) => (await s.db.execute(sql`select 1 from blob where user_id = ${me} and sha256 = ${sha}`)).rows.length > 0;
  assert.deepEqual([await has(kept.sha), await has(committed.sha), await has(dropped.sha)], [true, true, false]);
  assert.ok(!s.bucket.keys().includes(`u/${me}/${dropped.sha}`) && s.bucket.keys().includes(`u/${me}/${kept.sha}`));
  assert.deepEqual(((await s.db.execute(sql`select body from message`)).rows as {body: string}[]).map((m) => m.body), ['old and unread']);
  // Held thirty days and more: a server (its name with it) and a board; a signal and a proof minutes old; what was asked a day ago.
  await s.db.execute(sql`insert into server (id, name, gone_at) values ('oldoldoldold', 'Old', now() - interval '31 days'), ('newnewnewnew', 'New', now() - interval '29 days')`);
  await s.db.execute(sql`insert into address (address, server_id, name, domain, released_at) values ('old@length3.test', 'oldoldoldold', 'old', 'length3.test', now() - interval '1 day')`);
  await s.db.execute(sql`insert into board (id, server_id, name, gone_at) values ('boldboldbold', 'newnewnewnew', 'x', now() - interval '31 days'), ('bnewbnewbnew', 'newnewnewnew', 'y', null)`);
  await s.db.execute(sql`insert into signal (to_user, from_user, session, kind, data, created_at) values (${me}, ${her}, 's', 'offer', '', now() - interval '3 minutes')`);
  // Her sign-ins (a passkey's, a provider's) six minutes ago: no longer just now, so nothing of hers is held.
  await s.db.execute(sql`insert into guard (user_id, proof_session, proof_at, signed_session, signed_at) values (${her}, 'x', now() - interval '6 minutes', 'x', now() - interval '6 minutes')
    on conflict (user_id) do update set proof_session = 'x', proof_at = now() - interval '6 minutes', signed_session = 'x', signed_at = now() - interval '6 minutes'`);
  await s.db.execute(sql`insert into throttle (key, at) values ('k', now() - interval '2 days')`);
  const later = await sweep(s.db, s.bucket);
  assert.deepEqual([later.server, later.board, later.signal, later.guard, later.throttle], [1, 1, 1, 1, 1]);
  assert.deepEqual([await count(s, sql`select count(*)::int as n from server`), await count(s, sql`select count(*)::int as n from board`),
    await count(s, sql`select count(*)::int as n from address`)], [1, 1, 2]);
  // Nothing else went: the repo, its draft and its history are as they were.
  assert.deepEqual(((await s.call('GET', '/v1/repos/r', {token: ren})).json as unknown as {draft: object}).draft, {'k.txt': kept.sha});
  assert.equal(((await s.call('GET', '/v1/repos/r/log', {token: ren})).json as unknown[]).length, 1);
});

test('On Workers the app is made once, and each request uses the database it opened', async () => {
  const {scoped} = await import('../serve/worker.ts');
  const [one, two] = [await fresh(), await fresh()];
  const {db, at} = scoped(one);
  const auth = createAuth({db, secret: SECRET, baseURL: BASE, appOrigin: APP, rateLimit: false, dev: true});
  const app = createApp({db, auth, bucket: memoryBucket(), origins: [APP], providers: ['dev'], domain: 'length3.test', baseURL: BASE});
  let on = one;
  const ask = (url: string, init: RequestInit = {}) => at(on, () => app.request(url, {...init, headers: {Origin: APP, ...(init.headers as Record<string, string>)}}));
  globalThis.fetch = ((url: string | URL | Request, init?: RequestInit) => app.request(url as string, init)) as typeof fetch;
  const asked = await ask(`${BASE}/api/auth/sign-in/social`, {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({provider: 'dev', callbackURL: `${APP}/`})});
  const cookies = asked.headers.getSetCookie().map((c) => c.split(';')[0]).join('; ');
  const go = new URL(((await asked.json()) as {url: string}).url);
  const approve = new URL(`${BASE}/dev-oauth/approve`);
  for (const k of ['redirect_uri', 'state']) approve.searchParams.set(k, go.searchParams.get(k) ?? '');
  const back = (await ask(approve.toString())).headers.get('Location')!;
  const token = bearerOf((await ask(back, {headers: {Cookie: cookies}})).headers.getSetCookie())!;
  const repos = async () => (await ask(`${BASE}/v1/repos`, {headers: {Authorization: `Bearer ${token}`}})).status;
  // The session is in the database its sign-in's requests opened, and only there.
  assert.equal(await repos(), 200);
  on = two;
  assert.equal(await repos(), 401);
  on = one;
  assert.equal(await repos(), 200);
});

test('On Workers a sweep that fails fails its run, and says so', async () => {
  const worker = (await import('../serve/worker.ts')).default;
  // A database nobody answers for: the sweep's first step fails.
  const env = {DATABASE_URL: 'postgresql://nobody:nothing@127.0.0.1/none?sslmode=require', BETTER_AUTH_SECRET: crypto.randomUUID() + crypto.randomUUID(),
    BASE_URL: BASE, APP_ORIGIN: APP, BLOBS: {head: async () => null, get: async () => null, put: async () => undefined, delete: async () => undefined, list: async () => ({objects: [], truncated: false})}};
  const later: Promise<unknown>[] = [], said: unknown[][] = [];
  const error = console.error;
  console.error = (...a: unknown[]) => { said.push(a); };
  try {
    await assert.rejects(worker.scheduled({}, env, {waitUntil: (p) => { later.push(p); }}));
  } finally {
    console.error = error;
  }
  // Each step failed on its own, said as it failed; and the run as a whole.
  assert.ok(said.some((a) => a[0] === 'sweep failed'), JSON.stringify(said.map((a) => a[0])));
  assert.ok(said.some((a) => a[0] === 'sweep: repo failed'));
  // The connection is let go however the sweep went.
  assert.deepEqual((await Promise.allSettled(later)).map((r) => r.status), ['fulfilled']);
});

test('The room is counted as things come and go, and agrees with counting it all again; its stamp moves with the repo list', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const me = await idOf(s, t);
  const room = async () => (await s.db.execute(sql`select used, stamp from room where user_id = ${me}`)).rows[0] as {used: number; stamp: number};
  const recount = () => count(s, sql`select ((select coalesce(sum(bytes), 0) from blob where user_id = ${me}) + (select coalesce(sum(bytes), 0) from line where user_id = ${me})
    + (select coalesce(sum(bytes), 0) from cut where user_id = ${me}) + (select coalesce(sum(bytes), 0) from tree_node where user_id = ${me})
    + (select coalesce(sum(bytes), 0) from review where user_id = ${me}))::int as n`);
  const moved = async () => (await s.call('GET', '/v1/moved', {token: t})).json.repos as string;
  const a = (await upload(s, t, enc.encode('a'.repeat(500)))).sha, b = (await upload(s, t, enc.encode('b'))).sha, issue = (await upload(s, t, enc.encode('Fix：x\n'))).sha;
  const stamps = [await moved()];
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 0, set: {'a.txt': a, 'issue/001.md': issue}, remove: []}});
  stamps.push(await moved());
  await s.call('POST', '/v1/repos/r/cuts', {token: t, body: {version: 1, parent: null, title: 'one'}});
  stamps.push(await moved());
  await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 1, set: {'b.txt': b}, remove: ['a.txt']}});
  await s.call('POST', '/v1/repos/r/lines', {token: t, body: {issue: 'issue/001.md'}});
  assert.equal(new Set(stamps).size, stamps.length, stamps.join(' '));
  assert.equal((await room()).used, await recount());
  // What its draft's files take is read when the draft is written: b alone now, each blob once.
  const listed = (await s.call('GET', '/v1/repos', {token: t})).json as unknown as {name: string; bytes: number}[];
  assert.deepEqual(listed.map((r) => [r.name, r.bytes]), [['r', 1 + enc.encode('Fix：x\n').length]]);
  // A repo discarded takes all that hangs from it, and its room says so.
  await s.db.update(schema.repo).set({offAt: new Date(Date.now() - 31 * 86_400_000)});
  const before = await moved();
  await sweep(s.db, s.bucket);
  assert.notEqual(await moved(), before);
  const blobs = await count(s, sql`select coalesce(sum(bytes), 0)::int as n from blob where user_id = ${me}`);
  assert.deepEqual([(await room()).used, await recount()], [blobs, blobs]);
});

test('The service\'s role reads and writes rows, and nothing else', async () => {
  const s = await service();
  const as = async (q: ReturnType<typeof sql>) => {
    try { await s.db.transaction(async (tx) => { await tx.execute(sql`set local role remote_app`); await tx.execute(q); }); return 'done'; } catch { return 'refused'; }
  };
  assert.deepEqual(await Promise.all([
    as(sql`select count(*) from repo`), as(sql`insert into throttle (key) values ('k')`),
    as(sql`create table mine (x int)`), as(sql`drop table throttle`), as(sql`alter table repo drop constraint repo_name`), as(sql`truncate throttle`),
  ]), ['done', 'done', 'refused', 'refused', 'refused', 'refused']);
});

test('For research: nobody signs up, the link enters the one account, and nothing is shown to everyone', async () => {
  const key = 'k'.repeat(40);
  const s = await service({}, {enter: {as: 'banana000000', key}});
  assert.deepEqual((await s.call('GET', '/v1/about')).json, {passkey: false, providers: [], domain: 'length3.test', app: APP, enter: true});
  // A provider admits nobody, not even one this Remote could offer.
  const asked = await s.app.request(`${BASE}/api/auth/sign-in/social`, {method: 'POST', headers: {Origin: APP, 'Content-Type': 'application/json'},
    body: JSON.stringify({provider: 'dev', callbackURL: `${APP}/`})});
  const go = new URL(((await asked.json()) as {url: string}).url);
  const approve = new URL(`${BASE}/dev-oauth/approve`);
  for (const k of ['redirect_uri', 'state']) approve.searchParams.set(k, go.searchParams.get(k) ?? '');
  const back = (await s.app.request(approve.toString())).headers.get('Location')!;
  const done = await s.app.request(back, {headers: {Cookie: asked.headers.getSetCookie().map((c) => c.split(';')[0]).join('; ')}});
  assert.ok(!bearerOf(done.headers.getSetCookie()) && !(done.headers.get('Location') ?? '').includes('signed-in'), done.headers.get('Location') ?? '');
  assert.equal(await count(s, sql`select count(*)::int as n from "user"`), 0);
  // The link: a wrong key opens nothing; the key enters the one account, the same one each time.
  const enter = (k: unknown) => s.call('POST', '/v1/enter', {body: {key: k}});
  assert.deepEqual(await Promise.all(['', 'k'.repeat(39), 'k'.repeat(41), 42].map(async (k) => (await enter(k)).status)), [403, 403, 403, 403]);
  const a = await enter(key), b = await enter(key);
  assert.deepEqual([a.status, a.json.name, b.status], [200, 'banana000000', 200]);
  // In by the session's cookie alone, as any sign-in in a browser: no token said to the page.
  assert.deepEqual([a.json.token, a.headers.get('set-auth-token')], [undefined, null]);
  assert.match(a.headers.getSetCookie().join('\n'), /session_token=[^;]+;.*HttpOnly/i);
  // The latest entry is the one that proves the person is here.
  const t = bearerOf(b.headers.getSetCookie())!;
  const who = async (token: string) => ((await s.call('GET', '/api/auth/get-session', {token})).json as unknown as {user: {id: string}} | null)?.user.id;
  assert.ok((await who(t)) && (await who(t)) === (await who(bearerOf(a.headers.getSetCookie())!)));
  assert.equal(await count(s, sql`select count(*)::int as n from "user"`), 1);
  // A session made by the link ends a day after it was made, and using it does not draw it out.
  await s.call('GET', '/v1/repos', {token: t});
  assert.ok(await count(s, sql`select count(*)::int as n from session where extract(epoch from expires_at - created_at) between 86000 and 86500`) >= 2);
  // It works as any account does, and entering just now is proof enough to turn a repo off.
  assert.equal((await s.call('PATCH', '/v1/repos/r/draft', {token: t, body: {version: 0, set: {}, remove: []}})).status, 200);
  assert.equal((await s.call('POST', '/v1/repos/r/off', {token: t, body: {repo: 'r'}})).status, 200);
  // No passkey is added (one would let a link's holder back in after the key changed), and nothing goes to everyone.
  assert.equal((await s.call('POST', '/api/auth/passkey/generate-register-options', {token: t, body: {}})).status, 403);
  await s.call('POST', '/v1/inbox/addresses', {token: t, body: {name: 'banana'}});
  assert.equal((await s.call('PUT', '/v1/repos/r/seen', {token: t, body: {seen: 'everyone', as: 'me'}})).status, 403);
  const sid = (await s.call('POST', '/v1/servers', {token: t, body: {name: 'Lab', address: 'lab'}})).json as unknown as {boards: {id: string}[]};
  assert.equal((await s.call('PATCH', `/v1/boards/${sid.boards[0].id}`, {token: t, body: {open: true}})).status, 403);
  // Guessing is held off: an address that keeps trying is told to wait, even with the key.
  for (let i = 0; i < 20; i++) await enter('nope');
  assert.equal((await enter(key)).status, 429);
});

test('News: what came in that one has not seen, one\'s own only; a board read so far only goes forward', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio'), kai = await s.start('Kai');
  await named(s, [ren, 'ren'], [mio, 'mio'], [kai, 'kai']);
  const news = async (t: string) => (await s.call('GET', '/v1/news', {token: t})).json as unknown as {inbox: number; boards: {id: string; server: string; post: string}[]};
  assert.equal((await s.call('GET', '/v1/news')).status, 401);
  assert.deepEqual(await news(ren), {inbox: 0, boards: []});
  // A message not read yet is counted, request or not; opening the conversation reads it.
  await s.call('POST', '/v1/inbox/messages', {token: mio, body: {to: 'ren', body: 'hello'}});
  await s.call('POST', '/v1/inbox/messages', {token: kai, body: {to: 'ren', body: 'hi'}});
  assert.equal((await news(ren)).inbox, 2);
  // Someone blocked is not news.
  await accept(s, ren, 'kai', 'blocked');
  assert.equal((await news(ren)).inbox, 1);
  await s.call('POST', '/v1/inbox/threads/mio/read', {token: ren});
  assert.equal((await news(ren)).inbox, 0);
  assert.equal((await news(mio)).inbox, 0);

  // A board: a post by another is new to its people, never one's own, and never to someone not in it.
  await accept(s, ren, 'mio');
  const made = await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip', board: 'plan'}});
  const sid = made.json.id as string, bid = (made.json.boards as {id: string}[])[0].id;
  assert.equal((await s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: 'mio@length3.test'}})).status, 201);
  const mine = await s.call('POST', `/v1/boards/${bid}/posts`, {token: ren, body: {body: 'mine'}});
  assert.deepEqual((await news(ren)).boards, []);
  assert.deepEqual((await news(mio)).boards, [{id: bid, server: sid, post: mine.json.id, seen: ''}]);
  assert.deepEqual((await news(kai)).boards, []);
  // Read so far: by its people only, a post's id, and forward only.
  const seen = (t: string, post: unknown) => s.call('POST', `/v1/boards/${bid}/seen`, {token: t, body: {post}});
  assert.equal((await seen(kai, mine.json.id)).status, 404);
  assert.equal((await seen(mio, 'not a post')).status, 400);
  assert.equal((await seen(mio, mine.json.id)).status, 204);
  assert.deepEqual((await news(mio)).boards, []);
  const next = await s.call('POST', `/v1/boards/${bid}/posts`, {token: ren, body: {body: 'and then'}});
  assert.deepEqual((await news(mio)).boards, [{id: bid, server: sid, post: next.json.id, seen: mine.json.id}]);
  assert.equal((await seen(mio, next.json.id)).status, 204);
  // Another device that read less, later, takes nothing back.
  assert.equal((await seen(mio, mine.json.id)).status, 204);
  assert.deepEqual((await news(mio)).boards, []);
  // A board removed is not news.
  await s.call('POST', `/v1/boards/${bid}/posts`, {token: ren, body: {body: 'once more'}});
  assert.equal((await news(mio)).boards.length, 1);
  await s.call('DELETE', `/v1/boards/${bid}`, {token: ren});
  assert.deepEqual((await news(mio)).boards, []);
});

test('A post taken down answers nothing and is put back within a day, by whoever may take it down', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio');
  await named(s, [ren, 'ren'], [mio, 'mio']);
  await accept(s, ren, 'mio'); await accept(s, mio, 'ren');
  const made = await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip', board: 'plan'}});
  const sid = made.json.id as string, bid = (made.json.boards as {id: string}[])[0].id;
  await s.call('POST', `/v1/servers/${sid}/people`, {token: ren, body: {address: 'mio@length3.test'}});
  const p = (await s.call('POST', `/v1/boards/${bid}/posts`, {token: ren, body: {body: 'The west gate'}})).json.id as string;
  const read = async () => ((await s.call('GET', `/v1/boards/${bid}/posts`, {token: mio})).json.posts as {id: string}[]).map((x) => x.id);
  const back = (token: string) => s.call('POST', `/v1/boards/${bid}/posts/${p}/back`, {token});
  assert.equal((await back(ren)).status, 410);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/posts/${p}`, {token: ren})).status, 204);
  assert.deepEqual(await read(), []);
  assert.deepEqual((await s.call('GET', '/v1/news', {token: mio})).json.boards, []);
  assert.deepEqual((await s.call('GET', '/v1/search?q=gate', {token: ren})).json.posts, []);
  assert.equal((await s.call('DELETE', `/v1/boards/${bid}/posts/${p}`, {token: ren})).status, 404);
  assert.equal((await back(mio)).status, 410);
  assert.equal((await back(ren)).json.id, p);
  assert.deepEqual(await read(), [p]);
});

test('Search: every word, in any order and case, among one\'s own boards and messages only', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio'), kai = await s.start('Kai');
  await named(s, [ren, 'ren'], [mio, 'mio'], [kai, 'kai']);
  const made = await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip', board: 'plan'}});
  const bid = (made.json.boards as {id: string}[])[0].id;
  for (const body of ['Is the West gate shut?', 'The east lock sticks', '100% of it']) await s.call('POST', `/v1/boards/${bid}/posts`, {token: ren, body: {body}});
  await s.call('POST', '/v1/inbox/messages', {token: mio, body: {to: 'ren', body: 'The gate to the west was open'}});
  const look = async (token: string, q: string) => {
    const r = (await s.call('GET', `/v1/search?q=${encodeURIComponent(q)}`, {token})).json as unknown as {posts: {body: string; name: string; room: string}[]; messages: {address: string; mine: boolean}[]};
    return [r.posts.map((x) => x.body), r.messages.map((x) => x.address)];
  };
  assert.deepEqual(await look(ren, 'gate WEST'), [['Is the West gate shut?'], ['mio@length3.test']]);
  assert.deepEqual(await look(mio, 'gate west'), [[], ['ren@length3.test']]);
  assert.deepEqual(await look(kai, 'gate'), [[], []]);
  assert.deepEqual(await look(ren, '0%'), [['100% of it'], []]);
  assert.deepEqual(await look(ren, 'g'), [[], []]);
  assert.equal((await s.call('GET', '/v1/search?q=gate')).status, 401);
});

test('Asked into a server from the Inbox: in once they accept the one who asked, while that one is still in it', async () => {
  const s = await service();
  const ren = await s.start('Ren'), mio = await s.start('Mio'), kai = await s.start('Kai'), ana = await s.start('Ana');
  await named(s, [ren, 'ren'], [mio, 'mio'], [kai, 'kai'], [ana, 'ana']);
  const sid = (await s.call('POST', '/v1/servers', {token: ren, body: {name: 'Trip'}})).json.id as string;
  const people = async () => ((await s.call('GET', `/v1/servers/${sid}/people`, {token: ren})).json as unknown as {address: string}[]).map((p) => p.address);
  const ask = (from: string, to: string) => s.call('POST', '/v1/inbox/messages', {token: from, body: {to, body: 'Come into Trip', target: {server: sid}}});
  // Ren asks Mio: a request; Mio is not in it until Mio accepts Ren.
  assert.equal((await ask(ren, 'mio')).json.request, true);
  assert.deepEqual(await people(), ['ren@length3.test']);
  await accept(s, mio, 'ren');
  assert.deepEqual(await people(), ['ren@length3.test', 'mio@length3.test']);
  // Kai, not in it, cannot ask anyone into it: Ana accepting Kai puts Ana in nothing.
  await ask(kai, 'ana');
  await accept(s, ana, 'kai');
  assert.deepEqual(await people(), ['ren@length3.test', 'mio@length3.test']);
  // Mio asks Kai, then leaves before Kai answers: Kai answering by writing back (which accepts) comes into nothing.
  await ask(mio, 'kai');
  assert.equal((await s.call('DELETE', `/v1/servers/${sid}/people/mio@length3.test`, {token: mio})).status, 204);
  await s.call('POST', '/v1/inbox/messages', {token: kai, body: {to: 'mio', body: 'sure'}});
  assert.deepEqual(await people(), ['ren@length3.test']);
  // Blocking the one who asked puts no one in.
  await ask(ren, 'ana');
  await accept(s, ana, 'ren', 'blocked');
  assert.deepEqual(await people(), ['ren@length3.test']);
  // Writing back to the one who asked is accepting them, and comes in the same way.
  await ask(ren, 'kai');
  await s.call('POST', '/v1/inbox/messages', {token: kai, body: {to: 'ren', body: 'ok'}});
  assert.deepEqual(await people(), ['ren@length3.test', 'kai@length3.test']);
});

test('what a commit changed is counted by the database as the clients count it: files with a digest on either side, folders in path order', async () => {
  const s = await service();
  const t = await s.person('Folders');
  const d = async (x: string) => { const sha = await sha256(enc.encode(x)); await s.call('PUT', `/v1/blobs/${sha}`, {token: t, bytes: enc.encode(x)}); return sha; };
  const [one, two, three] = [await d('1'), await d('2'), await d('3')];
  // Bytewise, 'a.txt' comes before 'a/z.txt' ('.' < '/'): the top folder first. A folder kept empty (null) is no file.
  await s.call('PATCH', '/v1/repos/f/draft', {token: t, body: {version: 0, set: {'b/x': one, 'a/z.txt': two, 'a.txt': three, empty: null}, remove: []}});
  await s.call('POST', '/v1/repos/f/cuts', {token: t, body: {version: 1, parent: null, title: 'Start'}});
  const [{id}] = (await s.call('GET', '/v1/repos/f/log?summary=1', {token: t})).json as unknown as {id: string}[];
  // Then one file changed, one gone, one folder emptied: only what has a digest on either side counts.
  await s.call('PATCH', '/v1/repos/f/draft', {token: t, body: {version: 1, set: {'b/x': two, other: null}, remove: ['a/z.txt', 'empty']}});
  await s.call('POST', '/v1/repos/f/cuts', {token: t, body: {version: 2, parent: id, title: 'Next'}});
  const log = (await s.call('GET', '/v1/repos/f/log?summary=1', {token: t})).json as unknown as {title: string; files: number; folders: string[]}[];
  assert.deepEqual(log.map((c) => [c.title, c.files, c.folders]), [['Next', 2, ['a', 'b']], ['Start', 3, ['', 'a', 'b']]]);
});

test('a commit is kept as its root, the folders it did not change shared with its parent, and read whole or a path at a time', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const a = (await upload(s, t, enc.encode('a'))).sha, b = (await upload(s, t, enc.encode('b'))).sha;
  let tree: Record<string, string> = {};
  for (let i = 0; i < 60; i++) tree[`dir${i % 6}/f${i}.txt`] = a;
  let version = (await s.call('PATCH', '/v1/repos/delta/draft', {token: t, body: {version: 0, set: tree, remove: []}})).json.version as number;
  let parent: string | null = null;
  const made: {id: string; tree: Record<string, string>}[] = [];
  // How often a commit makes a tree whole (cut_tree), and how many folders the repo keeps.
  await s.db.execute(sql`set track_functions = 'pl'`);
  const wholes = async () => {
    await s.db.execute(sql`select pg_stat_force_next_flush()`);
    return Number(((await s.db.execute(sql`select coalesce(sum(calls), 0)::int as n from pg_stat_user_functions where funcname = 'cut_tree'`)).rows as {n: number}[])[0].n);
  };
  const nodes = () => count(s, sql`select count(*)::int as n from tree_node n join repo r on r.id = n.repo_id where r.name = 'delta'`);
  for (let k = 0; k < 20; k++) {
    // Each commit gives one file new contents and takes another away.
    const set = {[`dir${k % 6}/f${k}.txt`]: b}, gone = `dir${(k + 30) % 6}/f${k + 30}.txt`;
    version = (await s.call('PATCH', '/v1/repos/delta/draft', {token: t, body: {version, set, remove: [gone]}})).json.version as number;
    tree = {...tree, ...set};
    delete tree[gone];
    const [before, kept] = [await wholes(), await nodes()];
    const r = await s.call('POST', '/v1/repos/delta/cuts', {token: t, body: {version, parent, title: `Fix: ${k}`}});
    assert.equal(r.status, 201, r.text);
    // Made of the folders on the two paths changed and the root, the parent's tree never made whole.
    assert.equal(await wholes() - before, 0, `commit ${k}`);
    if (k) assert.ok(await nodes() - kept <= 3, `commit ${k} kept ${await nodes() - kept} folders`);
    parent = r.json.id as string;
    made.push({id: parent, tree: {...tree}});
  }
  // Each read whole, as it was committed: by itself, and in the log with its trees.
  for (const m of made) assert.deepEqual((await s.call('GET', `/v1/repos/delta/cuts/${m.id}`, {token: t})).json.tree, m.tree, m.id);
  const log = (await s.call('GET', '/v1/repos/delta/log?limit=50', {token: t})).json as unknown as {id: string; tree: Record<string, string>; files: number; folders: string[]}[];
  for (const m of made) assert.deepEqual(log.find((c) => c.id === m.id)?.tree, m.tree);
  // What each changed is still said without its tree: a file set and a file gone (the first, every file it has).
  assert.deepEqual(log.map((c) => c.files), [...Array(19).fill(2), 59]);
  assert.deepEqual(log[0].folders, ['dir1']);
  // One path of a commit, by its folders.
  const path = async (id: string, p: string) => ((await s.db.execute(sql`select cut_path(c.repo_id, c.id, ${p}) as sha from cut c where c.id = ${id}`)).rows[0] as {sha: string | null}).sha;
  assert.deepEqual([await path(made[0].id, 'dir0/f0.txt'), await path(made[19].id, 'dir0/f0.txt'), await path(made[19].id, 'dir0/f30.txt'), await path(made[19].id, 'dir0'), await path(made[19].id, 'nowhere/x')],
    [b, b, null, null, null]);
});

test('commits made along what changed come out as the trees they stand for, whatever was saved between them', async () => {
  const {applyDiff, clashes} = await import('../repos/repos.ts');
  const {changes} = await import('../bytes/trees.ts');
  const s = await service();
  const t = await s.start('Ren');
  const shas = [(await upload(s, t, enc.encode('1'))).sha, (await upload(s, t, enc.encode('22'))).sha];
  const names = ['a', 'a/b', 'a/c', 'a/b/x', 'a/b/y', 'd', 'd/e', 'd/e/f', 'g', 'h/i', 'h/j/k'];
  let draft: Record<string, string | null> = {'a/c': shas[0], 'd/e/f': shas[1], g: shas[0]};
  let version = (await s.call('PATCH', '/v1/repos/walk/draft', {token: t, body: {version: 0, set: draft, remove: []}})).json.version as number;
  let head: string | null = null, headTree: Record<string, string | null> = {};
  let seed = 11;
  const pick = <T>(xs: T[]) => { seed = (seed * 1103515245 + 12345) % 2147483648; return xs[seed % xs.length]; };
  const path = async (id: string, p: string) => ((await s.db.execute(sql`select cut_path(c.repo_id, c.id, ${p}) as sha from cut c where c.id = ${id}`)).rows[0] as {sha: string | null}).sha;
  for (let i = 0; i < 60; i++) {
    for (let k = 1 + (i % 2); k > 0; k--) {
      const set: Record<string, string | null> = {}, remove: string[] = [];
      for (let n = 1 + (i % 3); n > 0; n--) {
        const p = pick(names);
        if (pick([0, 1, 2]) === 0) { if (!(p in set)) remove.push(p); } else if (!remove.includes(p)) set[p] = pick([...shas, ...shas, null]);
      }
      const want = applyDiff(draft, set, remove);
      const r = await s.call('PATCH', '/v1/repos/walk/draft', {token: t, body: {version, set, remove}});
      if (r.status !== 200) continue;
      version = r.json.version as number;
      draft = want;
    }
    // The draft whole, or some of its paths by themselves (each as the draft has it, or gone).
    const only = pick([0, 0, 1]) ? null : [...new Set([pick(names), pick(names)])];
    const tree = only ? (() => { const x = {...headTree}; for (const p of only) { if (p in draft) x[p] = draft[p]; else delete x[p]; } return x; })() : draft;
    const c = await s.call('POST', '/v1/repos/walk/cuts', {token: t, body: {version, parent: head, title: `c${i}`, ...(only ? {paths: only} : {})}});
    if (only && clashes(tree).length) { assert.equal(c.status, 400, `${i} ${JSON.stringify({only, headTree, draft})}`); continue; }
    assert.equal(c.status, 201, `${i} ${c.text}`);
    const id = c.json.id as string;
    assert.deepEqual((await s.call('GET', `/v1/repos/walk/cuts/${id}`, {token: t})).json.tree, tree, `${i} ${JSON.stringify({only, draft})}`);
    const [logged] = (await s.call('GET', '/v1/repos/walk/log?limit=1&summary=1', {token: t})).json as unknown as {files: number; folders: string[]}[];
    assert.deepEqual([logged.files, logged.folders], [changes(headTree, tree).files, changes(headTree, tree).folders], `${i}`);
    for (const p of names) assert.equal(await path(id, p), typeof tree[p] === 'string' ? tree[p] : null, `${i} ${p}`);
    // What changed since the head, compared where the commits are kept: the paths that differ, as each has them.
    const differ = [...new Set([...Object.keys(headTree), ...Object.keys(tree)])].filter((p) => headTree[p] !== tree[p]);
    const pick2 = (x: Record<string, string | null>) => Object.fromEntries(differ.filter((p) => p in x).map((p) => [p, x[p]]));
    assert.deepEqual((await s.call('GET', `/v1/repos/walk/compare?from=${head ?? ''}&to=${id}`, {token: t})).json, {was: pick2(headTree), now: pick2(tree)}, `${i}`);
    head = id;
    headTree = tree;
  }
});

test('a merge made folder by folder comes out as the trees merged path by path, refusals, main\'s draft and what it takes and all', async () => {
  const {applyDiff, merge3} = await import('../repos/repos.ts');
  const s = await service();
  const t = await s.start('Ren');
  const shas = [(await upload(s, t, enc.encode('1'))).sha, (await upload(s, t, enc.encode('22'))).sha, (await upload(s, t, enc.encode('333'))).sha];
  const names = ['a/x', 'a/y', 'a/b/z', 'c', 'd/e', 'd/f/g', 'h'];
  let seed = 3;
  const pick = <T>(xs: T[]) => { seed = (seed * 1103515245 + 12345) % 2147483648; return xs[seed % xs.length]; };
  type T = Record<string, string | null>;
  const call = (m: string, p: string, body?: unknown) => s.call(m, p, {token: t, body});
  /** Some saves at random on a line, as the model lays them; the draft after. */
  const saves = async (repo: string, l: string, draft: T, version: number, n: number) => {
    for (let k = 0; k < n; k++) {
      const set: T = {}, remove: string[] = [];
      for (let m = 1 + (k % 2); m > 0; m--) { const p = pick(names); if (pick([0, 1, 2]) === 0) { if (!(p in set)) remove.push(p); } else if (!remove.includes(p)) set[p] = pick(shas); }
      const r = await call('PATCH', `/v1/repos/${repo}/draft${l === 'main' ? '' : `?line=${l}`}`, {version, set, remove});
      if (r.status === 200) { version = r.json.version as number; draft = applyDiff(draft, set, remove); }
    }
    return {draft, version};
  };
  const counts = async (repo: string) => (await s.db.execute(sql`select l.paths, l.bytes, l.file_bytes::int as files,
      (select count(*)::int from jsonb_object_keys(draft_flat(l.repo_id, l.name, l.base_root))) as "paths'", octet_length(draft_flat(l.repo_id, l.name, l.base_root)::text) as "bytes'",
      (select coalesce(sum(b.bytes), 0)::int from jsonb_each_text(draft_flat(l.repo_id, l.name, l.base_root)) e join blob b on b.user_id = l.user_id and b.sha256 = e.value) as "files'",
      (select count(*)::int from line_file f where f.repo_id = l.repo_id and f.line = 'main') as rows
    from line l join repo r on r.id = l.repo_id where r.name = ${repo} and l.name = 'main'`)).rows[0] as Record<string, number>;
  await s.db.execute(sql`set track_functions = 'all'`);
  const wholes = async () => {
    await s.db.execute(sql`select pg_stat_force_next_flush()`);
    return Number(((await s.db.execute(sql`select coalesce(sum(calls), 0)::int as n from pg_stat_user_functions where funcname in ('cut_tree', 'tree_flat', 'draft_flat')`)).rows as {n: number}[])[0].n);
  };
  let merged = 0, refused = 0;
  for (let i = 0; i < 24; i++) {
    const repo = `m${i}`, issue = 'issue/001.md';
    const start: T = {[issue]: shas[0], 'a/x': shas[0], 'a/b/z': shas[1], c: shas[2], 'd/e': shas[0]};
    let main = {draft: start, version: (await call('PATCH', `/v1/repos/${repo}/draft`, {version: 0, set: start, remove: []})).json.version as number};
    const base = (await call('POST', `/v1/repos/${repo}/cuts`, {version: main.version, parent: null, title: 'Start'})).json.id as string;
    assert.equal((await call('POST', `/v1/repos/${repo}/lines`, {issue})).status, 201);
    let work = await saves(repo, '001', start, 1, 1 + (i % 3));
    const fix = await call('POST', `/v1/repos/${repo}/cuts?line=001`, {version: work.version, parent: base, title: 'Fix'});
    assert.equal(fix.status, 201, fix.text);
    assert.equal((await call('POST', `/v1/repos/${repo}/lines/001/push`, {head: fix.json.id})).status, 200);
    // main moves on too, now and then a commit of its own, and keeps a draft of its own.
    let mainTree = start;
    if (i % 3 === 0) {
      main = await saves(repo, 'main', main.draft, main.version, 2);
      const c = await call('POST', `/v1/repos/${repo}/cuts`, {version: main.version, parent: base, title: 'Main'});
      assert.equal(c.status, 201, c.text);
      mainTree = main.draft;
    }
    main = await saves(repo, 'main', main.draft, main.version, i % 4);
    const change = (await call('POST', `/v1/repos/${repo}/changes`, {line: '001', title: 'Fix'})).json as unknown as {id: string; version: number};
    const before = await wholes();
    const r = await call('POST', `/v1/repos/${repo}/changes/${change.id}/merge`, {version: change.version});
    // No tree made whole, nor main's draft.
    assert.equal(await wholes(), before, `${i}`);
    const want = merge3(start, mainTree, work.draft), draft = merge3(mainTree, main.draft, want.tree);
    if (want.conflicts.length || draft.conflicts.length) {
      refused++;
      assert.deepEqual([r.status, r.json.conflicts, !!r.json.draft], [409, want.conflicts.length ? want.conflicts : draft.conflicts, !want.conflicts.length], `${i} ${r.text}`);
      continue;
    }
    merged++;
    assert.equal(r.status, 200, `${i} ${r.text}`);
    assert.deepEqual((await call('GET', `/v1/repos/${repo}/cuts/${r.json.merged}`)).json.tree, want.tree, `${i}`);
    assert.deepEqual((await call('GET', `/v1/repos/${repo}`)).json.draft, draft.tree, `${i}`);
    const c = await counts(repo);
    assert.deepEqual([c.paths, c.bytes, c.files], [c["paths'"], c["bytes'"], c["files'"]], `${i}`);
    work = {draft: {}, version: 0};
  }
  assert.ok(merged >= 8 && refused >= 2, `${merged} merged, ${refused} refused`);
});

test('a commit on one made before roots is made whole once, and those after it along what changed', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const me = await idOf(s, t);
  const a = (await upload(s, t, enc.encode('a'))).sha, b = (await upload(s, t, enc.encode('b'))).sha;
  const tree: Record<string, string | null> = {'a/x.txt': a, 'a/y.txt': a, 'b/z.txt': a, empty: null};
  let version = (await s.call('PATCH', '/v1/repos/old/draft', {token: t, body: {version: 0, set: tree, remove: []}})).json.version as number;
  // A commit as one was kept before roots: its tree whole, and the line's touched paths not known.
  const old = 'f'.repeat(64);
  await s.db.execute(sql`insert into cut (repo_id, id, user_id, parent, tree, title, time) select r.id, ${old}, ${me}, null, ${JSON.stringify(tree)}::jsonb, 'Before', now() from repo r where r.name = 'old'`);
  await s.db.execute(sql`update line set head = ${old}, pushed = ${old}, base_root = null where repo_id = (select id from repo where name = 'old')`);
  version = (await s.call('PATCH', '/v1/repos/old/draft', {token: t, body: {version, set: {'a/x.txt': b}, remove: ['b']}})).json.version as number;
  const one = await s.call('POST', '/v1/repos/old/cuts', {token: t, body: {version, parent: old, title: 'After'}});
  assert.equal(one.status, 201, one.text);
  const want = {'a/x.txt': b, 'a/y.txt': a, empty: null};
  assert.deepEqual((await s.call('GET', `/v1/repos/old/cuts/${one.json.id}`, {token: t})).json.tree, want);
  version = (await s.call('PATCH', '/v1/repos/old/draft', {token: t, body: {version, set: {'c/new.txt': a}, remove: []}})).json.version as number;
  const two = await s.call('POST', '/v1/repos/old/cuts', {token: t, body: {version, parent: one.json.id, title: 'Then'}});
  assert.deepEqual((await s.call('GET', `/v1/repos/old/cuts/${two.json.id}`, {token: t})).json.tree, {...want, 'c/new.txt': a});
  const log = (await s.call('GET', '/v1/repos/old/log?summary=1', {token: t})).json as unknown as {files: number; folders: string[]}[];
  assert.deepEqual(log.map((c) => [c.files, c.folders]), [[1, ['c']], [2, ['a', 'b']], [3, ['a', 'b']]]);
  // Compared with one made before roots (its tree whole, in the database), and from nothing.
  assert.deepEqual((await s.call('GET', `/v1/repos/old/compare?from=${old}&to=${one.json.id}`, {token: t})).json,
    {was: {'a/x.txt': a, 'b/z.txt': a}, now: {'a/x.txt': b}});
  assert.deepEqual((await s.call('GET', `/v1/repos/old/compare?to=${two.json.id}`, {token: t})).json, {was: {}, now: {...want, 'c/new.txt': a}});
  assert.equal((await s.call('GET', `/v1/repos/old/compare?from=${'0'.repeat(64)}&to=${two.json.id}`, {token: t})).status, 404);
  assert.equal((await s.call('GET', `/v1/repos/old/compare?to=${two.json.id}`, {token: await s.start('Bo')})).status, 404);
  // An issue's file committed by itself: the rest as the head has it.
  version = (await s.call('PATCH', '/v1/repos/old/draft', {token: t, body: {version, set: {'issue/001.md': a, 'a/y.txt': b}, remove: []}})).json.version as number;
  const only = await s.call('POST', '/v1/repos/old/cuts', {token: t, body: {version, parent: two.json.id, title: 'Issue', paths: ['issue/001.md']}});
  assert.deepEqual((await s.call('GET', `/v1/repos/old/cuts/${only.json.id}`, {token: t})).json.tree, {...want, 'c/new.txt': a, 'issue/001.md': a});
  // ... and the next commit of the draft has the rest.
  const next = await s.call('POST', '/v1/repos/old/cuts', {token: t, body: {version, parent: only.json.id, title: 'Rest'}});
  assert.deepEqual((await s.call('GET', `/v1/repos/old/cuts/${next.json.id}`, {token: t})).json.tree, {...want, 'a/y.txt': b, 'c/new.txt': a, 'issue/001.md': a});
  // A file made where the head has a file, committed by itself (the file it replaced left in), is refused; with it, taken.
  version = (await s.call('PATCH', '/v1/repos/old/draft', {token: t, body: {version, set: {'a/x.txt/deeper': a}, remove: ['a/x.txt']}})).json.version as number;
  const clash = await s.call('POST', '/v1/repos/old/cuts', {token: t, body: {version, parent: next.json.id, title: 'x', paths: ['a/x.txt/deeper']}});
  assert.deepEqual([clash.status, clash.json.path], [400, 'a/x.txt'], clash.text);
  const both = await s.call('POST', '/v1/repos/old/cuts', {token: t, body: {version, parent: next.json.id, title: 'x', paths: ['a/x.txt/deeper', 'a/x.txt']}});
  assert.equal(both.status, 201, both.text);
  assert.equal(((await s.call('GET', `/v1/repos/old/cuts/${both.json.id}`, {token: t})).json.tree as Record<string, string>)['a/x.txt/deeper'], a);
});

test('a save laid on the draft\'s rows comes out as the diff laid on a copy would, refusals and all, and what it takes as counted from the whole', async () => {
  const {applyDiff, clashes} = await import('../repos/repos.ts');
  const s = await service();
  const t = await s.start('Ren');
  const shas = [(await upload(s, t, enc.encode('1'))).sha, (await upload(s, t, enc.encode('22'))).sha];
  // What the line keeps of what its draft takes, as each save changed it, and the same counted again from its rows whole.
  const counts = async () => (await s.db.execute(sql`select l.paths, l.bytes, l.file_bytes::int as files,
      (select count(*)::int from jsonb_object_keys(draft_flat(l.repo_id, l.name, l.base_root))) as "paths'",
      octet_length(draft_flat(l.repo_id, l.name, l.base_root)::text) as "bytes'",
      (select coalesce(sum(b.bytes), 0)::int from jsonb_each_text(draft_flat(l.repo_id, l.name, l.base_root)) e join blob b on b.user_id = l.user_id and b.sha256 = e.value) as "files'"
    from line l join repo r on r.id = l.repo_id where r.name = 'same'`)).rows[0] as Record<string, number>;
  const names = ['a', 'a/b', 'a/c', 'a/b/x', 'd', 'd/e', 'd/e/f', 'g', 'h/i'];
  let draft: Record<string, string | null> = {a: shas[0], 'd/e': shas[1], g: shas[0]};
  let version = (await s.call('PATCH', '/v1/repos/same/draft', {token: t, body: {version: 0, set: draft, remove: []}})).json.version as number;
  let seed = 7;
  const pick = <T>(xs: T[]) => { seed = (seed * 1103515245 + 12345) % 2147483648; return xs[seed % xs.length]; };
  for (let i = 0; i < 150; i++) {
    const set: Record<string, string | null> = {}, remove: string[] = [];
    // Files (two blobs, so one may be named twice), and now and then a folder named beside what is in it.
    for (let n = 1 + (i % 3); n > 0; n--) {
      const p = pick(names);
      if (pick([0, 1, 2]) === 0) { if (!(p in set)) remove.push(p); } else if (!remove.includes(p)) set[p] = pick([...shas, ...shas, null]);
    }
    const want = applyDiff(draft, set, remove);
    const clash = clashes(want).filter((p) => !clashes(draft).includes(p));
    const r = await s.call('PATCH', '/v1/repos/same/draft', {token: t, body: {version, set, remove}});
    if (clash.length) { assert.equal(r.status, 400, `${i} ${JSON.stringify({set, remove})}`); continue; }
    assert.equal(r.status, 200, `${i} ${JSON.stringify({set, remove, draft})} ${r.text}`);
    version = r.json.version as number;
    draft = want;
    assert.deepEqual((await s.call('GET', '/v1/repos/same', {token: t})).json.draft, draft, `${i} ${JSON.stringify({set, remove})}`);
    const c = await counts();
    assert.deepEqual([c.paths, c.bytes, c.files], [c["paths'"], c["bytes'"], c["files'"]], `${i} ${JSON.stringify({set, remove, draft})}`);
  }
});

test('a save writes the rows it changes and no others, and a commit, a merge and work begun lay a draft down whole', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const a = (await upload(s, t, enc.encode('a'))).sha, b = (await upload(s, t, enc.encode('b'))).sha;
  const tree: Record<string, string> = {'issue/001.md': a};
  for (let i = 0; i < 200; i++) tree[`src/d${i % 7}/f${i}.ts`] = a;
  let version = (await s.call('PATCH', '/v1/repos/rows/draft', {token: t, body: {version: 0, set: tree, remove: []}})).json.version as number;
  // Each row by the transaction that last wrote it.
  const written = async (l = 'main') => new Map(((await s.db.execute(sql`select f.path, f.xmin::text as x from line_file f join repo r on r.id = f.repo_id
    where r.name = 'rows' and f.line = ${l}`)).rows as {path: string; x: string}[]).map((r) => [r.path, r.x]));
  const was = await written();
  version = (await s.call('PATCH', '/v1/repos/rows/draft', {token: t, body: {version, set: {'src/d1/f1.ts': b, 'new.txt': a}, remove: ['src/d2']}})).json.version as number;
  const now = await written();
  const changed = [...now].filter(([p, x]) => was.get(p) !== x).map(([p]) => p).sort();
  assert.deepEqual(changed, ['new.txt', 'src/d1/f1.ts']);
  assert.deepEqual([...was.keys()].filter((p) => !now.has(p)), Object.keys(tree).filter((p) => p.startsWith('src/d2/')));
  // A file set to what it was writes nothing.
  version = (await s.call('PATCH', '/v1/repos/rows/draft', {token: t, body: {version, set: {'src/d1/f1.ts': b}, remove: []}})).json.version as number;
  assert.deepEqual(await written(), now);
  // Work begun on an issue is its head's root and no rows, however many files: its draft is the head's tree.
  const head = (await s.call('POST', '/v1/repos/rows/cuts', {token: t, body: {version, parent: null, title: 'Start'}})).json.id as string;
  assert.equal((await s.call('POST', '/v1/repos/rows/lines', {token: t, body: {issue: 'issue/001.md'}})).status, 201);
  assert.equal((await written('001')).size, 0);
  assert.equal(Object.keys((await s.call('GET', '/v1/repos/rows?line=001', {token: t})).json.draft as object).length, now.size);
  // ... and main's own, committed, the same: its draft laid on its commit, no rows left.
  assert.equal((await written()).size, 0);
  const v1 = (await s.call('PATCH', '/v1/repos/rows/draft?line=001', {token: t, body: {version: 1, set: {'fix.c': b}, remove: ['src/d3']}})).json.version as number;
  const work = (await s.call('POST', '/v1/repos/rows/cuts?line=001', {token: t, body: {version: v1, parent: head, title: 'Fix'}})).json.id as string;
  assert.equal((await s.call('POST', '/v1/repos/rows/lines/001/push', {token: t, body: {head: work}})).status, 200);
  const change = (await s.call('POST', '/v1/repos/rows/changes', {token: t, body: {line: '001', title: 'Fix'}})).json as unknown as {id: string; version: number};
  assert.equal((await s.call('POST', `/v1/repos/rows/changes/${change.id}/merge`, {token: t, body: {version: change.version}})).status, 200);
  const main = (await s.call('GET', '/v1/repos/rows', {token: t})).json as unknown as {draft: Record<string, string>};
  assert.equal(main.draft['fix.c'], b);
  assert.ok(!Object.keys(main.draft).some((p) => p.startsWith('src/d3/')));
  assert.equal(main.draft['new.txt'], a);
  // Merged, main's draft is laid on the merge with no rows: what it had apart from its head it has now from the merge.
  assert.equal((await written()).size, 0);
});

test('a device that holds the draft at a version is answered what each save after it changed; one too far behind, the draft whole', async () => {
  const s = await service();
  const t = await s.start('Ren');
  const a = (await upload(s, t, enc.encode('a'))).sha, b = (await upload(s, t, enc.encode('b'))).sha;
  const save = async (version: number, set: Record<string, string | null>, remove: string[] = []) =>
    (await s.call('PATCH', '/v1/repos/since/draft', {token: t, body: {version, set, remove}})).json.version as number;
  const read = async (since: number) => (await s.call('GET', `/v1/repos/since?since=${since}`, {token: t})).json as unknown as
    {version: number; draft?: Record<string, string>; changes?: {set: Record<string, string>; remove: string[]}[]};
  let v = await save(0, {'a.txt': a, 'dir/b.txt': b, 'dir/c.txt': b});
  v = await save(v, {'a.txt': b});
  v = await save(v, {'new.txt': a}, ['dir']);
  // Nothing after it: nothing to say, and no draft.
  assert.deepEqual(await read(v), {...await read(v), changes: []});
  assert.equal((await read(v)).draft, undefined);
  // From version 1: the two saves after it, in order, as each was sent.
  assert.deepEqual((await read(1)).changes, [{set: {'a.txt': b}, remove: []}, {set: {'new.txt': a}, remove: ['dir']}]);
  // Not asked so, or asked from before what is kept, or from a version past it: the draft whole.
  assert.deepEqual((await s.call('GET', '/v1/repos/since', {token: t})).json.draft, {'a.txt': b, 'new.txt': a});
  for (let i = 0; i < 70; i++) v = await save(v, {'a.txt': i % 2 ? a : b});
  assert.ok((await read(1)).draft && !(await read(1)).changes);
  assert.equal((await read(v - 64)).changes?.length, 64);
  assert.ok((await read(v + 5)).draft);
});
