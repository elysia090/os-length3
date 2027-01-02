import {expect, test} from './fixtures.ts';
import type {App} from './app.ts';

// Forge's paper: a file is written in as in any editor and saves by itself; what was written can be undone after going
// elsewhere; saved in two places, one is asked which to keep, and nothing is lost meanwhile.

// Each test opens the app on 'hello', made from C's files and left open in Forge: made once for the worker and kept
// (fixtures.ts, helloC), as making it is new-repo.spec.ts's to see.
test.use({storageState: async ({helloC}, use) => { await use(helloC); }});

/** The text of an editor and what is selected in it, its direction too. */
const state = (app: App, path: string) =>
  app.forge.editor(path).evaluate((el: HTMLTextAreaElement) => ({text: el.value, start: el.selectionStart, end: el.selectionEnd, direction: el.selectionDirection}));

test.beforeEach(async ({app}) => { await app.newRepo.openInForge(); });

test('Ctrl+] moves the lines in by the file\'s own indent and Ctrl+[ out, keeps them selected, and one Undo takes it back before and after it is saved', async ({app}) => {
  // The page's clock is the test's from before anything is written here, so the pause that saves is passed, not waited out.
  await app.page.clock.install();
  const editor = app.forge.editor('README.md');
  const cases: {name: string; text: string; start: number; end: number; direction?: 'backward'; after: string}[] = [
    {name: 'a caret', text: 'ab\ncd\n', start: 1, end: 1, after: '\tab\ncd\n'},
    {name: 'part of a line', text: 'one two\nthree\n', start: 4, end: 7, after: '\tone two\nthree\n'},
    {name: 'two whole lines', text: 'one\ntwo\nthree\n', start: 0, end: 7, after: '\tone\n\ttwo\nthree\n'},
    {name: 'two lines selected backwards', text: 'one\ntwo\nthree\n', start: 1, end: 6, direction: 'backward', after: '\tone\n\ttwo\nthree\n'},
    {name: 'a selection ending in a newline', text: 'one\ntwo\nthree\n', start: 0, end: 8, after: '\tone\n\ttwo\nthree\n'},
    {name: 'a file indented with spaces', text: 'if (x) {\n  one;\ntwo;\n', start: 17, end: 17, after: 'if (x) {\n  one;\n  two;\n'},
  ];
  for (const c of cases) {
    await editor.fill(c.text);
    await editor.evaluate((el: HTMLTextAreaElement, c) => { el.focus(); el.setSelectionRange(c.start, c.end, c.direction ?? 'forward'); }, c);
    await editor.press('Control+BracketRight');
    const done = await state(app, 'README.md');
    expect(done.text, c.name).toBe(c.after);
    // What was selected is still selected, moved with its lines.
    expect(done.text.slice(done.start, done.end).replace(/^[\t ]+|(?<=\n)[\t ]+/g, ''), c.name).toBe(c.text.slice(c.start, c.end));
    if (c.direction) expect(done.direction, c.name).toBe('backward');
    await editor.press('Control+z');
    expect(await state(app, 'README.md'), c.name).toMatchObject({text: c.text, start: c.start, end: c.end});
  }
  // Out by one: a tab, or the spaces of one indent.
  await editor.fill('\tone\n    two\nthree\n');
  await editor.evaluate((el: HTMLTextAreaElement) => { el.focus(); el.setSelectionRange(2, 12); });
  await editor.press('Control+BracketLeft');
  expect(await state(app, 'README.md')).toMatchObject({text: 'one\ntwo\nthree\n', start: 1, end: 7});
  // Saved in between (a pause in writing saves it): Undo and Redo still go both ways.
  await editor.fill('one\ntwo\n');
  await editor.evaluate((el: HTMLTextAreaElement) => { el.focus(); el.setSelectionRange(0, 7); });
  await editor.press('Control+BracketRight');
  await app.page.clock.runFor(700);
  await expect(app.forge.fileState('README.md')).toBeHidden();
  await editor.press('Control+z');
  expect(await state(app, 'README.md')).toMatchObject({text: 'one\ntwo\n', start: 0, end: 7});
  await editor.press('Control+Shift+z');
  expect((await state(app, 'README.md')).text).toBe('\tone\n\ttwo\n');
});

test('Alt and an arrow move what is written, the lines up and down and the letters sideways; Enter keeps the indent', async ({app}) => {
  const editor = app.forge.editor('README.md');
  const at = async (text: string, start: number, end = start) => {
    await editor.fill(text);
    await editor.evaluate((el: HTMLTextAreaElement, [a, b]) => { el.focus(); el.setSelectionRange(a, b); }, [start, end]);
  };
  await at('one\ntwo\nthree\n', 5);
  await editor.press('Alt+ArrowUp');
  expect(await state(app, 'README.md')).toMatchObject({text: 'two\none\nthree\n', start: 1, end: 1});
  await editor.press('Alt+ArrowDown');
  await editor.press('Alt+ArrowDown');
  expect(await state(app, 'README.md')).toMatchObject({text: 'one\nthree\ntwo\n', start: 11, end: 11});
  // One Undo takes the last move back, the caret with it.
  await editor.press('Control+z');
  expect(await state(app, 'README.md')).toMatchObject({text: 'one\ntwo\nthree\n', start: 5, end: 5});
  // The letter after the caret, and what is selected, moved a letter, the caret before it, the selection kept.
  await at('ab', 0);
  await editor.press('Alt+ArrowRight');
  expect(await state(app, 'README.md')).toMatchObject({text: 'ba', start: 1, end: 1});
  await at('abcd', 1, 3);
  await editor.press('Alt+ArrowLeft');
  expect(await state(app, 'README.md')).toMatchObject({text: 'bcad', start: 0, end: 2});
  // A new line keeps the indent of the one it breaks.
  await at('\tif (x)\n', 7);
  await editor.press('Enter');
  expect(await state(app, 'README.md')).toMatchObject({text: '\tif (x)\n\t\n', start: 9});
});

test('a press on a line\'s number selects that line; below the text, the caret goes to its end', async ({app}) => {
  const editor = app.forge.editor('src/main.c');
  await app.forge.show('src/main.c');
  const text = await editor.inputValue();
  const lines = text.split('\n');
  const gutter = app.main.locator('.file-paper[data-path="src/main.c"] .gutter');
  const box = (await gutter.boundingBox())!;
  const height = box.height / Math.max(lines.length, 1);
  for (const n of [3, 4, 2]) {
    await app.page.mouse.click(box.x + box.width / 2, box.y + (n - 0.5) * height);
    await expect(editor).toBeFocused();
    await expect.poll(() => app.forge.selected('src/main.c')).toBe(lines[n - 1]);
  }
  // Below the text, as before: the caret at the end.
  const sheet = (await app.main.locator('.file-paper[data-path="src/main.c"]').boundingBox())!;
  await app.page.mouse.click(sheet.x + sheet.width / 2, sheet.y + sheet.height - 120);
  expect(await editor.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([text.length, text.length]);
});

test('what was written is undone after going to Runtime and back, and to another repo and back; Redo writes it again', async ({app}) => {
  // The page's clock is the test's from before anything is written here, so the pause that saves is passed, not waited out.
  await app.page.clock.install();
  await app.newRepo.make('other');
  await app.forge.open('hello');
  const editor = app.forge.editor('README.md');
  const was = await editor.inputValue();
  await editor.click();
  await app.page.keyboard.press('Control+End');
  // One edit, one Undo (typed key by key, each key is its own step, as it was before).
  await app.page.keyboard.insertText('typed here');
  // A pause in writing saves it.
  await app.page.clock.runFor(700);
  await expect(app.forge.fileState('README.md')).toBeHidden();

  await app.rail.go('runtime');
  await app.rail.go('forge');
  await editor.focus();
  await app.page.keyboard.press('Control+z');
  await expect(editor).toHaveValue(was);
  await app.page.keyboard.press('Control+Shift+z');
  await expect(editor).toHaveValue(`${was}typed here`);

  await app.forge.open('other');
  await expect(app.forge.editor('README.md')).toBeVisible();
  await app.forge.open('hello');
  await editor.focus();
  await app.page.keyboard.press('Control+z');
  await expect(editor).toHaveValue(was);
});

test('Apple Option arrows pass through the editor without rewriting text or cancelling native movement', async ({app}) => {
  const editor = app.forge.editor('README.md');
  await editor.fill('one two');
  await editor.focus();
  const observed = await editor.evaluate((area: HTMLTextAreaElement) => {
    const original = Object.getOwnPropertyDescriptor(navigator, 'platform');
    Object.defineProperty(navigator, 'platform', {value: 'MacIntel', configurable: true});
    let inputs = 0;
    const changed = () => inputs++;
    area.addEventListener('input', changed);
    try {
      return ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].flatMap((key) => [false, true].map((shiftKey) => {
        area.setSelectionRange(4, 4);
        const e = new KeyboardEvent('keydown', {key, altKey: true, shiftKey, bubbles: true, cancelable: true});
        area.dispatchEvent(e);
        return {key, shiftKey, prevented: e.defaultPrevented, value: area.value, inputs};
      }));
    } finally {
      area.removeEventListener('input', changed);
      if (original) Object.defineProperty(navigator, 'platform', original);
      else delete (navigator as unknown as {platform?: string}).platform;
    }
  });
  for (const result of observed) {
    expect(result.prevented, `${result.key}, shift=${result.shiftKey}`).toBe(false);
    expect(result.value).toBe('one two');
    expect(result.inputs).toBe(0);
  }
  // Synthetic events verify the app's handlers, not the OS's word movement. A macOS run still checks native
  // Option/Shift+Option selection and Undo with real key events.
});

test('a file is read where it was left, its caret with it, after another file and another place', async ({app}) => {
  const long = Array.from({length: 120}, (_, i) => `line ${i + 1}`).join('\n');
  await app.forge.editFile('README.md', long);
  const editor = app.forge.editor('README.md'), paper = app.main.locator('.file-paper[data-path="README.md"]');
  await editor.evaluate((el: HTMLTextAreaElement) => { const at = el.value.indexOf('line 80'); el.setSelectionRange(at, at); });
  await editor.press('ArrowDown');
  await expect.poll(() => paper.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  const at = await paper.evaluate((el) => el.scrollTop);
  await app.forge.show('src/main.c');
  await app.forge.show('README.md');
  await expect.poll(() => paper.evaluate((el) => el.scrollTop)).toBe(at);
  await app.rail.go('runtime');
  await app.rail.go('forge');
  await expect.poll(() => paper.evaluate((el) => el.scrollTop)).toBe(at);
  await expect.poll(() => app.forge.lineChosen('README.md')).toBe('line 81');
});

test('the keys an editor knows: Ctrl+K and Ctrl+P search, Ctrl+` goes to the Prompt and back to the same line', async ({app}) => {
  const editor = app.forge.editor('README.md');
  await editor.focus();
  for (const key of ['Control+k', 'Control+p']) {
    await app.page.keyboard.press(key);
    await expect(app.search.field).toBeFocused();
    await app.page.keyboard.press('Escape');
    await expect(editor).toBeFocused();
  }
  await app.page.keyboard.press('Control+Backquote');
  await expect(app.forge.promptBox).toBeFocused();
  await app.page.keyboard.press('Control+Backquote');
  await expect(editor).toBeFocused();
});

test('a line found is opened with the caret on it, and follows what is saved since', async ({app}) => {
  await app.forge.editFile('README.md', '# hello\n\nWritten in Forge.\n');
  await app.search.find('Written');
  await expect(app.search.rows.filter({hasText: 'Written in Forge'})).toBeVisible();
  await app.search.close();
  await app.forge.editFile('README.md', '# hello\n\none\ntwo\n\nWritten in Forge.\n');
  await app.search.find('Written');
  await app.search.rows.filter({hasText: 'Written in Forge'}).click();
  await expect(app.forge.editor('README.md')).toBeFocused();
  await expect.poll(() => app.forge.lineChosen('README.md')).toBe('Written in Forge.');
  await app.forge.editFile('README.md', '# hello\n\nWrote it in Forge.\n');
  await app.search.find('Written');
  await expect(app.search.rows.filter({hasText: 'Written in Forge'})).toHaveCount(0);
});

test('a text grown past what Forge saves says so, keeps what was written, and is saved whole when asked', async ({app}) => {
  await app.forge.write('big.txt');
  const editor = app.forge.editor('big.txt');
  /** `text` put in at once, as a paste or a cut is. */
  const put = (text: string) => editor.evaluate((el: HTMLTextAreaElement, t) => {
    el.value = t;
    el.dispatchEvent(new InputEvent('input', {bubbles: true, inputType: 'insertFromPaste'}));
  }, text);
  await put(`${'x'.repeat(99)}\n`.repeat(3000));
  await editor.press('Control+s');
  const ask = app.main.getByRole('group', {name: 'File too large to save here'});
  await expect(app.forge.fileState('big.txt')).toHaveText('Not saved: over 262 KB');
  await expect(ask).toContainText('It is 300 KB now, and Forge saves up to 262 KB.');
  await expect(editor).toHaveValue(/^x{99}\n/);
  await put('small again\n');
  await editor.press('Control+s');
  await expect(ask).toBeHidden();
  await put(`${'y'.repeat(99)}\n`.repeat(3000));
  await editor.press('Control+s');
  await ask.getByRole('button', {name: 'Save it whole'}).click();
  await expect(app.forge.fileState('big.txt')).toHaveText('The first 262 KB of 300 KB, to read only');
});
