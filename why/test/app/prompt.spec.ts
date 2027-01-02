import {existsSync} from 'node:fs';
import type {App} from './app.ts';
import {expect, test} from './fixtures.ts';
import {WEBROOT_MANIFEST} from './paths.ts';

// The repo's shell at the foot of Forge's paper. Tab completes a path from the repo's tree as the store has it, so it
// needs no shell running. The rest runs the root's BusyBox sh in the machine: slow, so tagged @slow and run with
// SELFTEST_SLOW=1, as CI does, with the root in why/app/public/webroot (`npm run webroot`, or
// `node why/build/fetch-webroot.ts` from the release), which the build then carries.

// Each test opens the app on 'hello', made from C's files and left open in Forge: made once for the worker and kept
// (fixtures.ts, helloC), as making it is new-repo.spec.ts's and file.spec.ts's to see.
test.use({storageState: async ({helloC}, use) => { await use(helloC); }});

test.beforeEach(async ({app}) => { await app.rail.go('forge'); });

/** Whether a line run still has the terminal: no prompt line waits then. */
const foot = (app: App) => app.forge.prompt.locator('.shell-foot');
const busy = (app: App) => expect(foot(app)).toHaveAttribute('data-running', '');
const waits = (app: App) => expect(foot(app)).not.toHaveAttribute('data-running', '', {timeout: 30_000});

test('→ at the end, and Tab, complete a path in the repo, and say the choices when there are several', async ({app}) => {
  await app.forge.openPrompt();
  const box = app.forge.promptBox;
  await box.fill('cat sr');
  await box.press('ArrowRight');
  await expect(box).toHaveValue('cat src/');
  await box.press('ArrowRight');
  await expect(box).toHaveValue('cat src/main.c ');
  await expect(box).toBeFocused();

  await box.fill('ls ./');
  await box.press('ArrowRight');
  await expect(box).toHaveValue('ls ./');
  await expect(app.forge.promptSays('Makefile')).toContainText('src/');
  // Anything else written there and the choices go.
  await box.press('d');
  await expect(app.forge.promptSays('Makefile')).toHaveCount(0);

  // Tab completes too, as at a terminal, and never leaves the line.
  await box.fill('cat sr');
  await box.press('Tab');
  await expect(box).toHaveValue('cat src/');
  await expect(box).toBeFocused();
  await box.fill('');
  await box.press('Tab');
  await expect(box).toBeFocused();
});

test.describe('the Prompt running', {tag: '@slow'}, () => {
  test.skip(!process.env.SELFTEST_SLOW, '@slow: SELFTEST_SLOW=1 runs it');
  test.beforeEach(async ({app}) => {
    // Asked for, it is run: without the Prompt's files that is a failure, not a skip.
    expect(existsSync(WEBROOT_MANIFEST), 'Build or stage the app web root before running Prompt selftests').toBe(true);
    test.setTimeout(300_000);
    await app.forge.startPrompt('hello');
  });

  test('Ctrl+D ends what reads the terminal (cat ends) and the shell reads on; Ctrl+C at the prompt line lets the line written go', async ({app}) => {
    const box = app.forge.promptBox, out = app.forge.prompt.locator('.term-out');
    await box.fill('cat');
    await box.press('Enter');
    await busy(app);
    await box.fill('abc');
    await box.press('Enter');
    await expect(out).toContainText(/abc\s+abc/);
    await box.press('Control+d');
    await waits(app);
    await box.fill('echo still');
    await box.press('Enter');
    await expect(out).toContainText(/^still$/m);
    // A line written and let go: said cut, the prompt line again, nothing run.
    await box.fill('echo never');
    await box.press('Control+c');
    await expect(box).toHaveValue('');
    await expect(out).toContainText('echo never^C');
    await expect(out).not.toContainText(/^never$/m);
  });

  test('the line\'s keys are a terminal\'s: Ctrl+A and Ctrl+E to its start and end, Ctrl+U and Ctrl+W cut back, Ctrl+L clears the screen', async ({app}) => {
    const box = app.forge.promptBox, out = app.forge.prompt.locator('.term-out');
    await box.fill('echo abc def');
    await box.press('Control+a');
    await box.press('X');
    await expect(box).toHaveValue('Xecho abc def');
    await box.press('Control+e');
    await box.press('Z');
    await expect(box).toHaveValue('Xecho abc defZ');
    await box.press('Control+w');
    await expect(box).toHaveValue('Xecho abc ');
    await box.press('Control+u');
    await expect(box).toHaveValue('');
    await app.forge.run('echo seen');
    await expect(out).toContainText(/^seen$/m);
    await box.press('Control+l');
    await expect(out).not.toContainText('seen');
    await waits(app);
  });

  test('Ctrl+Z stops what runs, a job the shell holds, and fg brings it back; a pipeline\'s group is put in front whole', async ({app}) => {
    const box = app.forge.promptBox, out = app.forge.prompt.locator('.term-out');
    await box.fill('sleep 30');
    await box.press('Enter');
    await busy(app);
    // Stopped once it is seen running (the line under the terminal says so), as a person would: pressed before the
    // shell has put it in front, ^Z is the shell's, which an interactive shell lets go by, as on any terminal.
    await expect(app.forge.prompt.locator('.term-activity')).toContainText(/Running|Waiting/, {timeout: 30_000});
    await box.press('Control+z');
    await expect(out).toContainText(/Stopped\s+sleep 30/);
    await waits(app);
    await app.forge.run('jobs');
    // jobs's own listing (^Z's line says Stopped too) and the prompt after it: fg typed sooner is echoed before them.
    await expect(out).toContainText(/jobs\n\[1\]\+\s+Stopped\s+sleep 30/);
    await waits(app);
    await box.fill('fg');
    await box.press('Enter');
    // Brought back: the shell says the job's line as it puts it in front again, and it runs on till cut.
    await expect(out).toContainText(/^sleep 30$/m);
    await busy(app);
    await box.press('Control+c');
    await waits(app);
    for (let i = 0; i < 3; i++) await app.forge.run('echo 日本語テスト | wc -m');
    await expect(out).toContainText(/^7$/m);
    await expect(out).not.toContainText('process group');
  });

  test('ECHO put out hides what is typed (read -s: a dot for each letter, nothing said, nothing kept); stty echo, reset and a program killed keep the line the box\'s', async ({app}) => {
    const box = app.forge.promptBox, out = app.forge.prompt.locator('.term-out'), page = app.forge.prompt.page();
    await box.fill('read -s pw; echo "got ${#pw}"');
    await box.press('Enter');
    await expect(page.locator('.shell-foot[data-hushed]')).toHaveCount(1);
    await box.fill('hunter2');
    await box.press('Enter');
    await expect(out).toContainText(/^got 7$/m);
    await expect(out).not.toContainText('hunter2');
    await expect(page.locator('.shell-foot[data-hushed]')).toHaveCount(0);
    // Put back as a terminal's own are (stty echo, reset): the line stays the box's, no screen of its own.
    await app.forge.run('stty echo; reset; tty');
    await expect(out).toContainText(/^\/dev\/pts\/0$/m);
    await waits(app);
    await expect(page.locator('.shell-foot[data-raw]')).toHaveCount(0);
    await app.forge.run('echo still');
    await expect(out).toContainText(/^still$/m);
    await expect(page.locator('.vt-screen')).toHaveCount(0);
    // A program killed while it read each key as it came: the shell's line is a line again, not a screen.
    await app.forge.run("sh -c 'stty -icanon -echo; kill -9 $$'");
    await expect(out).toContainText('Killed');
    await waits(app);
    await expect(page.locator('.vt-screen')).toHaveCount(0);
    await app.forge.run('echo whole');
    await expect(out).toContainText(/^whole$/m);
  });

  test('exit ends the shell where it is: its last output stays, and a line written there starts it anew', async ({app}) => {
    await app.forge.run('echo before');
    await expect(app.forge.prompt).toContainText(/^before$/m);
    await app.forge.promptBox.fill('exit');
    await app.forge.promptBox.press('Enter');
    await expect(app.forge.prompt.locator('.term-end')).toBeVisible();
    await expect(app.forge.prompt).toContainText(/^before$/m);
    await app.forge.prompt.getByRole('button', {name: 'Restart'}).click();
    await app.forge.run('echo again');
    await expect(app.forge.prompt).toContainText(/^again$/m, {timeout: 60_000});
    await expect(app.forge.prompt).not.toContainText('before');
  });

  test('a line running has no prompt line after it, as a terminal has none till it is done; the line written is moved up at once', async ({app}) => {
    await waits(app);
    await app.forge.promptBox.fill('sleep 1; echo done');
    await app.forge.promptBox.press('Enter');
    await expect(app.forge.prompt.locator('.term-out')).toContainText('sleep 1; echo done');
    await busy(app);
    await expect(app.forge.prompt.locator('.term-out')).toContainText('done', {timeout: 30_000});
    await waits(app);
  });

  test('ls lists the repo\'s files in columns, as on a terminal 80 wide, and ↑ in the box brings the line back', async ({app}) => {
    await app.forge.run('ls');
    await expect(app.forge.prompt).toContainText('Makefile');
    await expect(app.forge.prompt).toContainText('README.md');
    // Its output is a terminal's screen to it: the names side by side, not one under another.
    await expect(app.forge.prompt.locator('.term-out')).toContainText(/Makefile\s{2,}\S/);
    // The line run is the terminal's to come back to, as a shell's: ↑ in the box.
    await app.forge.promptBox.press('ArrowUp');
    await expect(app.forge.promptBox).toHaveValue('ls');
    await expect(app.forge.promptBox).toBeFocused();
  });

  test('the line one writes at stands where the shell waits: its prompt is said once, and says where one has gone', async ({app}) => {
    await expect(app.forge.prompt.locator('.term-out > .ps.waits')).toBeHidden();
    await expect(app.forge.prompt.locator('.shell-ps')).toHaveText('$');
    await app.forge.run('cd src');
    await expect(app.forge.prompt.locator('.shell-ps')).toHaveText('src $');
    await expect(app.forge.prompt.locator('.term-out > .ps:not(.waits)').first()).toHaveText('/root/hello $ ');
  });

  test('clear clears what the Prompt shows, and Ctrl+C on a run says ^C where it was cut, as a terminal does', async ({app}) => {
    const out = app.forge.prompt.locator('.term-out');
    await app.forge.run('ls');
    await expect(out).toContainText('Makefile');
    await app.forge.run('clear');
    await expect(out).not.toContainText('Makefile');
    await app.forge.promptBox.fill('sleep 5');
    await app.forge.promptBox.press('Enter');
    await expect(app.forge.promptBox).toHaveValue('');
    await expect(app.forge.prompt.locator('.term-activity')).toContainText(/Running|Waiting/, {timeout: 30_000});
    await app.forge.promptBox.press('Control+c');
    await expect(out).toContainText('^C');
    await waits(app);
    // A flood cut: what it had on its way and not yet shown goes with it, as a terminal flushes its output on ^C, so
    // ^C stands at the foot, where the run was cut, not buried under a megabyte of y. (yes is sent at the prompt line,
    // as a person sends it once clear has come back.)
    await app.forge.run('clear');
    await expect(out).not.toContainText('sleep 5');
    await app.forge.promptBox.fill('yes');
    await app.forge.promptBox.press('Enter');
    await expect(out).toContainText('y\ny\ny');
    await app.forge.promptBox.press('Control+c');
    await waits(app);
    await expect.poll(async () => (await out.textContent())?.slice(-20)).toMatch(/y\n\^C\n\/root\/hello \$ ?$/);
  });

  test('several lines sent at once run as they would one after another, the shell waiting once after them all', async ({app}) => {
    const out = app.forge.prompt.locator('.term-out');
    await app.forge.promptBox.fill('x=42\necho "sum=$((x + 8))"\nfor i in 1 2; do\n  echo "it=$i"\ndone');
    await app.forge.promptBox.press('Enter');
    await expect(out).toContainText('it=2');
    // What they print together, as they print it: no prompt line said for each line read, nor > for a line going on.
    const said = await out.innerText();
    expect(said).toMatch(/sum=50\s+it=1\s+it=2/);
    expect(said).not.toMatch(/\/root\/hello \$ \/root\/hello \$|^> /m);
    await waits(app);
  });

  test('↑ and ↓ walk the lines run before, and come back to what was being written', async ({app}) => {
    await app.forge.run('echo one');
    await expect(app.forge.prompt).toContainText(/^one$/m);
    await app.forge.run('echo two');
    await expect(app.forge.prompt).toContainText(/^two$/m);

    const box = app.forge.promptBox;
    await box.fill('ec');
    await box.press('ArrowUp');
    await expect(box).toHaveValue('echo two');
    await box.press('ArrowUp');
    await expect(box).toHaveValue('echo one');
    await box.press('ArrowDown');
    await expect(box).toHaveValue('echo two');
    await box.press('ArrowDown');
    await expect(box).toHaveValue('ec');
  });

  test('a run that takes a while says how long it has run, until it is done', async ({app}) => {
    await app.forge.run('sleep 4; echo slept');
    await expect(app.forge.prompt.getByText(/^Running \([2-9]s\)/)).toBeVisible({timeout: 30_000});
    await expect(app.forge.prompt).toContainText(/^slept$/m, {timeout: 60_000});
    await expect(app.forge.prompt.getByText(/^Running /)).toHaveCount(0);
  });

  test('Runtime lists it while it runs and stops it there; Forge then says so under what it printed', async ({app}) => {
    await app.forge.run('echo before-stop');
    await expect(app.forge.prompt).toContainText(/^before-stop$/m);
    await app.runtime.stopPrompts();
    await expect(app.runtime.repo('hello')).toContainText('Only on this device');
    await app.rail.go('forge');
    await expect(app.forge.prompt.locator('.term-end')).toContainText('Stopped');
    const out = (await app.forge.prompt.getByText('before-stop', {exact: true}).boundingBox())!, end = (await app.forge.prompt.locator('.term-end').boundingBox())!;
    expect(end.y).toBeGreaterThanOrEqual(out.y + out.height);
    expect(Math.abs(end.x - out.x)).toBeLessThan(2);
    await app.forge.prompt.getByRole('button', {name: 'Restart'}).click();
    await app.forge.run('echo up');
    await expect(app.forge.prompt).toContainText(/^up$/m, {timeout: 60_000});
  });

  test('a repo whose Prompt waits takes another name, its Prompt stopped for it', async ({app}) => {
    await app.forge.run('true');
    await app.rail.go('home');
    await app.home.of(app.home.repo('hello'));
    await app.home.line('Rename').click();
    await app.main.locator('.name-in').fill('hullo');
    await app.page.keyboard.press('Enter');
    await expect(app.home.repo('hullo')).toBeVisible();
    await app.runtime.open('Storage');
    await expect(app.runtime.running).toHaveCount(0);
  });

  test('what it showed is there come back from Git and from Home', async ({app}) => {
    await app.forge.run('echo kept-here');
    await expect(app.forge.prompt).toContainText(/^kept-here$/m);
    for (const place of ['git', 'home'] as const) {
      await app.rail.go(place);
      await app.rail.go('forge');
      await app.forge.openPrompt();
      await expect(app.forge.prompt).toContainText(/^kept-here$/m);
    }
  });

  test('a dotfile saved while it runs says it is read when it starts again', async ({app}) => {
    await app.forge.run('true');
    await app.runtime.open('Dotfiles');
    const names = app.runtime.room.locator('.dot-names'), again = app.runtime.room.getByRole('button', {name: 'Start again'});
    await names.getByRole('button', {name: 'New dotfile…'}).click();
    await names.getByRole('textbox').fill('.profile');
    await names.getByRole('textbox').press('Enter');
    await app.runtime.room.locator('.dot-text').fill('export EDITOR=vi\n');
    await again.click();
    await expect(again).toHaveCount(0);
  });
});

test.describe('the Prompt, started by writing to it', {tag: '@slow'}, () => {
  test.skip(!process.env.SELFTEST_SLOW, '@slow: SELFTEST_SLOW=1 runs it');

  test('a repo shown starts no Prompt: none runs until its line is written at, and the line sent then waits for it', async ({app}) => {
    test.setTimeout(300_000);
    await app.runtime.open('Storage');
    await expect(app.runtime.running).toHaveCount(0);
    await app.rail.go('forge');
    await app.forge.openPrompt();
    await app.forge.promptBox.fill('echo first');
    await app.forge.promptBox.press('Enter');
    await expect(app.forge.promptBox).toHaveValue('');
    await expect(app.forge.prompt).toContainText(/^first$/m, {timeout: 240_000});
    await app.runtime.open('Storage');
    await expect(app.runtime.running).toContainText('hello');
  });
});

test('Enter runs the line, as a terminal\'s does, Shift+Enter is a new line, and confirming a conversion never runs it', async ({app}) => {
  // Once the Prompt is up (before, a line sent waits for its first prompt line).
  await app.forge.startPrompt('hello');
  const box = app.forge.promptBox;
  await box.fill('echo one');
  await box.press('Shift+Enter');
  await expect(box).toHaveValue('echo one\n');
  // An Enter that confirms what an input method composes is the composing's, not a run.
  await box.fill('echo composing');
  await box.evaluate((el: HTMLTextAreaElement) => el.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', isComposing: true, bubbles: true, cancelable: true})));
  await expect(box).toHaveValue('echo composing');
  await box.fill('echo entered');
  await box.press('Enter');
  await expect(box).toHaveValue('');
  await expect(app.forge.prompt).toContainText(/^entered$/m);
});

test('the Prompt is a real terminal: colours as programs give them, a line rewritten in place, and vi has every key', async ({app}) => {
  test.setTimeout(240_000);
  await app.forge.openPrompt();
  const box = app.forge.promptBox, out = app.forge.prompt.locator('.term-out');
  await box.fill(`printf '\\033[1;31mred\\033[0m plain\\n'; for i in 1 2 3; do printf '\\rstep %s' $i; done; echo`);
  await box.press('Enter');
  await expect(out).toContainText('step 3', {timeout: 120_000});
  // Red, bold as the page's own red; the counter counted in place, one line.
  await expect(out.locator('span', {hasText: /^red$/})).toHaveCSS('font-weight', '700');
  expect(await out.innerText()).not.toMatch(/step 1|step 2/);
  // vi on the whole screen: keys are its, Tab and Escape too (not the desk's), and what it writes is the file.
  await box.fill('vi README.md');
  await box.press('Enter');
  await expect(app.page.locator('.vt-screen')).toBeVisible({timeout: 120_000});
  await expect(app.page.locator('.vt-screen')).toContainText('README.md');
  await app.page.keyboard.press('G');
  await app.page.keyboard.press('o');
  await app.page.keyboard.press('Tab');
  await app.page.keyboard.type('Written in vi.');
  await app.page.keyboard.press('Escape');
  // (A beat after it, as a hand gives: Escape and : at once read as one key, Alt and :, as at any terminal.)
  await app.page.waitForTimeout(300);
  await app.page.keyboard.type(':wq');
  await app.page.keyboard.press('Enter');
  await expect(app.page.locator('.vt-screen')).toHaveCount(0, {timeout: 60_000});
  // Given back, the line one types at is the box's again. Back shows the live document without stopping that shell.
  await expect(app.page.locator('.shell-foot[data-raw]')).toHaveCount(0);
  await app.forge.backFromPrompt();
  await expect(app.forge.editor('README.md')).toHaveValue(/\n\tWritten in vi\.\n?$/, {timeout: 60_000});
  await app.forge.openPrompt();
  await box.fill('echo after');
  await box.press('Enter');
  await expect(out).toContainText(/^after$/m);
});

test('what draws on a screen runs on it: a pager, an editor, top and htop, a picker; watch draws in place; each gives the line back', async ({app}) => {
  test.setTimeout(600_000);
  await app.forge.openPrompt();
  const box = app.forge.promptBox, out = app.forge.prompt.locator('.term-out'), screen = app.page.locator('.vt-screen');
  const p = app.page;
  // Each one's screen comes up saying what it shows, takes its keys, and goes; the box is the line one types at again.
  const runs: [string, string, () => Promise<void>][] = [
    ['less README.md', 'README', () => p.keyboard.press('q')],
    ['top', 'PID', () => p.keyboard.press('q')],
    ['htop', 'Load', () => p.keyboard.press('q')],
    ['nano notes.txt', 'GNU nano', async () => {
      await p.keyboard.type('From nano.');
      await p.keyboard.press('Control+X');
      await expect(screen).toContainText('Save modified buffer');
      await p.keyboard.press('y');
      await expect(screen).toContainText('Write to File');
      await p.keyboard.press('Enter');
    }],
    ["printf 'alpha\\nbeta\\ngamma\\n' | fzf", 'gamma', async () => {
      await p.keyboard.type('bet');
      await expect(screen).toContainText('1/3');
      await p.keyboard.press('Enter');
    }],
  ];
  for (const [line, shows, leave] of runs) {
    await box.fill(line);
    await box.press('Enter');
    await expect(screen).toBeVisible({timeout: 150_000});
    await expect(screen).toContainText(shows, {timeout: 60_000});
    await leave();
    await expect(screen, line).toHaveCount(0, {timeout: 60_000});
    await expect(p.locator('.shell-foot[data-raw]')).toHaveCount(0);
    // The shell's prompt line again before the next is typed, as a person waits for it (typed sooner, a line is typed
    // ahead, echoed before the prompt as a terminal echoes it).
    await waits(app);
  }
  // What fzf was given back to the shell, and what nano wrote, are where they belong.
  await expect(out).toContainText(/^beta$/m);
  await box.fill('cat notes.txt');
  await box.press('Enter');
  await expect(out).toContainText(/^From nano\.$/m, {timeout: 60_000});
  await waits(app);
  // watch draws in place on the Prompt's own lines, again each second, until Ctrl+C.
  await box.fill('watch -n 1 date +%s');
  await box.press('Enter');
  await expect(out).toContainText('Every 1.0s', {timeout: 120_000});
  const first = (await out.innerText()).match(/^\d{10}$/m)?.[0];
  await expect.poll(async () => (await out.innerText()).match(/^\d{10}$/m)?.[0], {timeout: 30_000}).not.toBe(first);
  // (Caps Lock on: the key comes as C, and is still Ctrl+C to what runs.)
  await box.dispatchEvent('keydown', {key: 'C', code: 'KeyC', ctrlKey: true, bubbles: true, cancelable: true});
  await expect(app.forge.prompt).toContainText('^C', {timeout: 15_000});
  await waits(app);
  await box.fill('echo after watch');
  await box.press('Enter');
  await expect(out).toContainText(/^after watch$/m, {timeout: 60_000});
});
