import type {Page} from '@playwright/test';
import type {App} from './app.ts';
import {expect, personName, test} from './fixtures.ts';

// The Agent: one key given in Runtime, and then `agent` and what to do, written at the Prompt. The line is the person's;
// what the Agent does and says comes on a paper of its own beside the file, played at a person's pace, the person's shell
// left to them. The maker is played here (its key's form is Anthropic's): its list of models, a ping, and each turn of its
// model's as `turns` says it (the conversation so far in, its next words and tools out).

test.use({storageState: async ({helloC}, use) => { await use(helloC); }});

// This value belongs only to maker()'s intercepted provider. Build its required shape from visibly
// non-secret text so the real form validator and passkey paths run without a supplied credential.
const TEST_AGENT_MARKER = 'LOCAL_TEST_PROVIDER_NO_CREDENTIAL';
const TEST_AGENT_INPUT = `sk-ant-api03-${TEST_AGENT_MARKER.padEnd(91, '_')}00AA`;
const TEST_AGENT_DISPLAY = 'sk-ant-…00AA';
const CORS = {'access-control-allow-origin': '*', 'access-control-allow-headers': '*', 'access-control-allow-methods': '*'};

interface Asked { system?: string; tools?: {name: string}[]; messages: {role: string; content: unknown}[] }
type Block = {type: 'text'; text: string} | {type: 'tool_use'; id: string; name: string; input: Record<string, unknown>};

/** The maker, played: what each piece of work was told is kept in `told`; `turns` gives the model's next turn, `ms` after
 * it is asked (a model takes a moment: what the Agent does then comes while what it did before is still being played). */
async function maker(page: Page, told: string[], turns: (asked: Asked) => Block[], ms = 0) {
  await page.route('https://api.anthropic.com/**', async (route) => {
    const r = route.request();
    if (r.method() === 'OPTIONS') return route.fulfill({status: 204, headers: CORS});
    if (r.headers()['x-api-key'] !== TEST_AGENT_INPUT)
      return route.fulfill({status: 401, headers: CORS, json: {error: {message: 'Expected the local example input.'}}});
    if (r.url().endsWith('/models')) return route.fulfill({headers: CORS, json: {data: [{id: 'model-one', created_at: '2025-01-01T00:00:00Z'}]}});
    const asked = r.postDataJSON() as Asked;
    // The ping that finds the model the key opens: no tools offered.
    if (!asked.tools) return route.fulfill({headers: CORS, json: {content: [{type: 'text', text: 'Ready'}]}});
    if (asked.messages.length === 1) told.push(asked.system ?? '');
    const content = turns(asked);
    if (ms) await new Promise((res) => setTimeout(res, ms));
    return route.fulfill({headers: CORS, json: {content, stop_reason: content.some((c) => c.type === 'tool_use') ? 'tool_use' : 'end_turn'}});
  });
}

/** What the last tool given back said, in the conversation so far. */
const given = (asked: Asked) => ((asked.messages.at(-1)?.content as {content?: string}[] | undefined)?.[0]?.content ?? '');


/** The key given in Runtime, shown by its two ends from then on. */
async function give(app: App) {
  await app.runtime.open('Agent');
  await app.runtime.room.getByLabel('The Agent’s key', {exact: true}).last().fill(TEST_AGENT_INPUT);
  await app.runtime.room.getByRole('button', {name: 'Use', exact: true}).click();
  await expect(app.runtime.room).toContainText(TEST_AGENT_DISPLAY);
  await expect(app.runtime.room).toContainText('model-one');
}
/** `agent` and `question` written at the Prompt of the repo Forge shows. */
async function ask(app: App, question: string) {
  await app.rail.go('forge');
  await app.forge.promptBox.fill(`agent ${question}`);
  await app.forge.promptBox.press('Enter');
}
const paper = (app: App) => app.main.getByRole('region', {name: 'Agent', exact: true});

test('asked at the Prompt, the Agent answers on its own paper beside the file, and the shell stays the person’s; the key taken away, the line says so', async ({app}) => {
  const told: string[] = [];
  await maker(app.page, told, () => [{type: 'text', text: 'Run it so:\n\n```sh\nmake\n```\n'}]);
  await give(app);
  await app.rail.go('forge');
  await app.forge.show('README.md');
  await ask(app, 'How is it built?');
  await expect(paper(app).locator('.agent-asked')).toHaveText('How is it built?');
  await expect(paper(app).locator('.agent-words')).toContainText('Run it so:');
  await expect(paper(app).locator('.answer-code')).toHaveText('make');
  const file = (await app.forge.editor('README.md').boundingBox())!, beside = (await paper(app).boundingBox())!;
  expect(file.x + file.width, 'beside the file, not over it').toBeLessThanOrEqual(beside.x);
  expect(told[0]).toContain('"hello"');
  expect(told[0]).toContain('The file in front of the person: README.md');
  await app.forge.openPrompt();
  await expect(app.forge.promptBox).toHaveValue('');
  await expect(app.forge.prompt).toContainText('agent How is it built?');
  await expect(app.forge.prompt).not.toContainText('Run it so:');

  await app.runtime.open('Agent');
  await app.runtime.room.getByRole('button', {name: 'Remove', exact: true}).click();
  await app.runtime.slip.getByRole('button', {name: 'Remove', exact: true}).click();
  await expect(app.runtime.room.getByRole('button', {name: 'Use', exact: true})).toBeVisible();
  await ask(app, 'Again?');
  await expect(app.forge.prompt).toContainText('agent: No API key configured on this device; set one in Runtime');
});

test('with a passkey the key is sealed by it: kept as given nowhere, and opened once a visit when the Agent is asked', async ({app}, info) => {
  await maker(app.page, [], () => [{type: 'text', text: 'Sealed and answered.'}]);
  await app.signIn(personName(info));
  await app.main.getByRole('button', {name: 'Add a passkey'}).first().click();
  await app.remote.open('Sign-in');
  await expect(app.remote.room).toContainText('1 passkey opens this account');
  await give(app);
  await expect(app.runtime.room).toContainText('Sealed by your passkey');
  expect((await app.kept()).includes(TEST_AGENT_MARKER), 'the key, as given, is in nothing the page keeps').toBe(false);
  await app.page.reload();
  await app.settled();
  await ask(app, 'Still there?');
  await expect(paper(app).locator('.agent-words')).toContainText('Sealed and answered.');
});

test.describe('at work', () => {
  test.use({storageState: undefined});

  /** `repo` on the work of an issue of its own. */
  async function atWork(app: App, repo: string, title: string) {
    await app.newRepo.make(repo);
    await give(app);
    await app.git.write(repo, title);
    await app.git.step('Start').click();
    await expect(app.git.foot.getByRole('button', {name: 'Back to main'})).toBeVisible();
  }

  test('handed an issue’s work, it reads and writes its files, each step a line, and the editor follows', async ({signedIn: app}) => {
    const told: string[] = [];
    await maker(app.page, told, (asked) => {
      const turn = asked.messages.filter((m) => m.role === 'assistant').length, was = given(asked).trimEnd();
      if (turn === 0) return [{type: 'text', text: 'Looking at the README.'}, {type: 'tool_use', id: 't1', name: 'read', input: {path: 'README.md'}}];
      if (turn === 1) return [{type: 'tool_use', id: 't2', name: 'edit', input: {path: 'README.md', edits: [{oldText: was, newText: `${was}\n\nBuild it with make.`}]}}];
      return [{type: 'text', text: 'Added how it is built to the README.'}];
    });
    await atWork(app, 'hello', 'How to build');
    await ask(app, 'Say in the README how it is built.');
    await expect(paper(app).getByRole('button', {name: 'Read README.md'})).toBeVisible();
    await expect(paper(app).getByRole('button', {name: 'Edited README.md (+2 −0)'})).toBeVisible();
    await expect(paper(app).locator('.agent-words').last()).toContainText('Added how it is built to the README.');
    await expect(app.forge.editor('README.md')).toHaveValue(/\n\nBuild it with make\.\n$/);
    expect(told[0]).toContain('How to build');
    expect(told[0]).toContain('write the files that must change');
  });

  test('what it changes on seeing a run is shown after that run’s output, never before it', async ({signedIn: app}) => {
    const {page} = app;
    // A script written, run, seen to print a value never set, mended, and run again.
    const script = '#!/bin/sh\nn=0\nwhile read -r line; do\n  n=$((n + 1))\ndone\necho "$count lines"\n';
    await maker(page, [], (asked) => {
      const turn = asked.messages.filter((m) => m.role === 'assistant').length;
      if (turn === 0) return [{type: 'tool_use', id: 'w', name: 'write', input: {path: 'count.sh', content: script}}];
      if (turn === 1) return [{type: 'tool_use', id: 'b1', name: 'bash', input: {command: 'sh count.sh < README.md'}}];
      if (turn === 2) return [{type: 'text', text: 'It prints a variable that is never set.'},
        {type: 'tool_use', id: 'e2', name: 'edit', input: {path: 'count.sh', edits: [{oldText: 'echo "$count lines"', newText: 'echo "$n lines"'}]}}];
      return [{type: 'text', text: 'It prints $n now.'}];
    }, 700);
    await atWork(app, 'say', 'Say the value');
    await app.rail.go('forge');
    await page.evaluate(() => {
      const at = {ran: 0, mended: 0};
      Object.assign(window, {at});
      const look = () => {
        if (!at.ran && /< README\.md\s*lines/.test(document.querySelector('.agent-term')?.textContent ?? '')) at.ran = performance.now();
        if (!at.mended && [...document.querySelectorAll('textarea')].some((t) => t.value.includes('echo "$n lines"'))) at.mended = performance.now();
        if (!at.ran || !at.mended) requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    });
    await ask(app, 'Write count.sh: it counts the lines of what comes in.');
    const seen = () => page.evaluate(() => (window as unknown as {at: {ran: number; mended: number}}).at);
    await expect.poll(async () => (await seen()).mended, {timeout: 60_000}).toBeGreaterThan(0);
    const at = await seen();
    expect(at.ran).toBeGreaterThan(0);
    expect(at.mended).toBeGreaterThan(at.ran);
  });
});
