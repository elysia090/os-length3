// The app as a person meets it, in its own words: the folders' tabs, the
// pages' parts, what one does there. Specs say what a person does
// (`app.rail.go('forge')`, `app.newRepo.make('hello', {template: 'C'})`,
// `app.forge.editFile('README.md', '…')`) and assert what they see.
//
// Everything is found by role and accessible name, the way assistive
// technology finds it, never by CSS class: a page restyled keeps its tests,
// and a word changed is changed here once. Nothing waits a fixed time: each
// step waits for what it needs (Playwright's auto-waiting and web-first
// assertions).

import {expect, type Locator, type Page} from '@playwright/test';
import TEMPLATES from '../../repo/templates.json' with {type: 'json'};

/** The places, as their tabs name them. */
export const PLACES = {
  home: 'Home', forge: 'Forge', git: 'Git', server: 'Server', inbox: 'Inbox', runtime: 'Runtime', remote: 'Remote',
} as const;
export type Place = keyof typeof PLACES;

/** The username a person is given at the first sign-in, made of their display name ('Ada 1a2b3c4d' → 'ada-1a2b3c4d'). */
export const handleOf = (name: string) => name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 31);

/** `text` as a regular expression that matches it literally. */
export const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

export class App {
  readonly page: Page;
  readonly rail: Rail;
  readonly me: MeMenu;
  readonly home: Home;
  readonly newRepo: NewRepo;
  readonly forge: Forge;
  readonly file: Files;
  readonly git: Git;
  readonly search: Search;
  readonly remote: Remote;
  readonly runtime: Runtime;
  readonly inbox: Inbox;
  readonly server: Server;
  readonly stripe: Stripe;

  constructor(page: Page) {
    this.page = page;
    this.rail = new Rail(this);
    this.me = new MeMenu(this);
    this.home = new Home(this);
    this.newRepo = new NewRepo(this);
    this.forge = new Forge(this);
    this.file = new Files(this);
    this.git = new Git(this);
    this.search = new Search(this);
    this.remote = new Remote(this);
    this.runtime = new Runtime(this);
    this.inbox = new Inbox(this);
    this.server = new Server(this);
    this.stripe = new Stripe(this);
  }

  /** The page the rail chose. */
  get main(): Locator { return this.page.getByRole('main'); }

  /**
   * This browser has a platform authenticator that says yes at once (Chromium's virtual one,
   * over CDP): a passkey made or asked for here is made or given without a person at a sensor.
   */
  async withPasskeys() {
    const cdp = await this.page.context().newCDPSession(this.page);
    await cdp.send('WebAuthn.enable');
    await cdp.send('WebAuthn.addVirtualAuthenticator', {options: {
      protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true,
      isUserVerified: true, automaticPresenceSimulation: true, hasPrf: true,
    }});
  }

  /** Everything this page keeps where a page keeps things (cookies scripts read, storage, IndexedDB), as text. */
  async kept(): Promise<string> {
    return this.page.evaluate(async () => {
      const out: string[] = [document.cookie, JSON.stringify({...localStorage}), JSON.stringify({...sessionStorage})];
      const text = (_k: string, v: unknown) => (v instanceof Uint8Array || v instanceof ArrayBuffer ? new TextDecoder().decode(v) : typeof v === 'bigint' ? String(v) : v);
      for (const {name} of await indexedDB.databases()) {
        const db = await new Promise<IDBDatabase>((ok, no) => { const r = indexedDB.open(name!); r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
        for (const store of db.objectStoreNames) {
          const all = await new Promise<unknown[]>((ok, no) => { const r = db.transaction(store).objectStore(store).getAll(); r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
          out.push(...all.map((v) => JSON.stringify(v, text)));
        }
        db.close();
      }
      return out.join('\n');
    });
  }

  /** Open the app and wait until it has drawn what it knows. */
  async open() {
    await this.page.goto('/');
    await this.settled();
  }

  /** The actual first place is drawn and the first look at the Remote is done. */
  async settled() {
    // The busy marker can clear as the restored place's module is still coming in.
    await expect(this.main).toHaveAttribute('data-place', /\S/);
    await expect(this.main).not.toHaveAttribute('aria-busy', 'true');
  }

  /**
   * Answer an ask with `yes`: a deed that comes under the pointer holds still a moment (so a double
   * click cannot answer it), so it is pressed until the ask (`ask`) is gone. Pressed again soon: the
   * moment is half a second (SETTLE, why/app/pages/kit/common.ts), and a press it takes disables the deed
   * until it is done, so a press while it is being done waits for it rather than doing it twice.
   */
  async answer(yes: Locator, ask: Locator) {
    await expect(async () => {
      if (await yes.isVisible()) await yes.click({timeout: 1000});
      await expect(ask).toBeHidden({timeout: 300});
    }).toPass({intervals: [100], timeout: 15_000});
  }

  /**
   * The person comes back to this window: the app looks at once for what came meanwhile (the
   * Remote's changes, messages, posts), as it does otherwise every little while. Headless, a
   * window never loses its focus, so it is said to it as the browser says it.
   */
  async comeBack() {
    await this.page.evaluate(() => window.dispatchEvent(new Event('focus')));
  }

  /** Who is signed in here (as the development provider was told), and the username they were given. */
  person = '';
  get handle() { return handleOf(this.person); }

  /** Sign in through the Remote's development provider as `name`; back on Remote, signed in. */
  async signIn(name: string) {
    await this.rail.go('remote');
    await this.main.getByRole('button', {name: 'Continue with Development'}).click();
    await this.atProvider(name);
    await this.settled();
    await expect(this.remote.part('Repos')).toBeVisible();
  }

  /**
   * At the development provider, gone to from a sign-in card: who one is there (`name`), then what why asks
   * of it, answered `answer` (Allow signs in; Cancel goes back with nothing shared). (Not reached: the card says
   * why, in its alert.)
   */
  async atProvider(name: string, answer: 'Allow' | 'Cancel' = 'Allow') {
    if (answer === 'Allow') this.person = name;
    await expect(this.page, 'the provider\'s page').toHaveTitle(/Development provider/);
    await this.page.getByRole('textbox', {name: 'Name'}).fill(name);
    await this.page.getByRole('button', {name: 'Continue'}).click();
    await expect(this.page.getByRole('heading', {name: 'why wants to access your Development account'})).toBeVisible();
    await this.page.getByRole('button', {name: answer, exact: true}).click();
  }
}

class Part {
  protected readonly app: App;
  constructor(app: App) { this.app = app; }
  protected get page() { return this.app.page; }
  protected get main() { return this.app.main; }
}

/** The folders' tabs: every place is one press away, from every other. The Remote's comes out while one is there. */
class Rail extends Part {
  get tabs() { return this.main.locator('.place-tab:visible'); }
  button(place: Place): Locator { return this.main.locator(`.place-tab[data-to="${place}"]`).filter({visible: true}); }

  async go(place: Place) {
    const at = this.page.locator('#page');
    if (await at.getAttribute('data-place') === place) return;
    if (place === 'remote' && !await this.button(place).count()) {
      await this.go('home');
      const menu = await this.app.me.open();
      await menu.getByRole('menuitem', {name: /^(Remote|Sign in)$/}).first().click();
    } else await this.button(place).click();
    await expect(at).toHaveAttribute('data-place', place);
    await expect(at).not.toHaveAttribute('aria-busy', 'true');
  }
}

/** What can be done with a thing, or what a name chooses among: the one slip, wherever it is called from. */
class Slip extends Part {
  get slip() { return this.page.locator('.menu'); }
  line(word: string | RegExp) { return this.slip.locator('.menu-line', {hasText: typeof word === 'string' ? new RegExp(`^${escape(word)}$`) : word}); }
  /** The slip of `thing`, from its key (the one after its words, shown while it is pointed at or has the keyboard). */
  async of(thing: Locator) {
    await thing.click({button: 'right'});
    await expect(this.slip).toBeVisible();
    return this.slip;
  }
}

/** One's own name on Home, and what is under it. */
class MeMenu extends Slip {
  get name() { return this.main.locator('.person-name'); }
  async open() {
    await this.app.rail.go('home');
    await this.main.locator('.person > .more-key').press('Enter');
    await expect(this.slip).toBeVisible();
    return this.slip;
  }
  /** Sign out, asked first (what stays in this browser): answered with Sign out, or Take off and sign out. */
  async signOut(deed: 'Sign out' | 'Take off and sign out' = 'Sign out') {
    await (await this.open()).locator('[data-deed="sign-out"]').click();
    await this.app.answer(this.slip.getByRole('button', {name: deed, exact: true}), this.slip);
  }
  /** Another language: the app speaks it at once. */
  async language(to: string) {
    await (await this.open()).locator('[data-deed="language"]').click();
    await this.slip.getByRole('menuitemradio', {name: to}).click();
  }
}

/** A list of things to do, on Home or beside a thread: a box, its words, a note; the last line is the next one. */
class Tasks extends Slip {
  get todo(): Locator { return this.main.locator('.tasks'); }
  get items() { return this.todo.locator('.task:not(.task-next, .task-gone)'); }
  item(words: string) { return this.items.filter({has: this.page.getByText(words, {exact: true})}); }
  get next() { return this.todo.locator('.task-next .task-title'); }
  title(item: Locator) { return item.locator('.task-title'); }
  note(item: Locator) { return item.locator('.task-note'); }
  mark(item: Locator) { return item.locator('.task-box'); }
  async add(...words: string[]) {
    await this.next.click();
    for (const w of words) { await this.page.keyboard.type(w); await this.page.keyboard.press('Enter'); }
    // The word before the colon is its kind, and stands apart from what is to be done.
    await expect(this.items.locator('.task-title').getByText(words.at(-1)!.replace(/^(?:Feat|Fix|Buy): /, ''), {exact: true})).toBeVisible();
  }
}

/** Home: one's name and repos at the left, what there is to do today, what was lately in hand at the right. */
class Home extends Tasks {
  get repos() { return this.main.locator('.home-repos'); }
  repo(name: string) { return this.repos.locator(`[data-repo="${name}"] .index-row`); }
  get lately() { return this.main.locator('.lately'); }
}

/** A repo made where it will stand: on the index's last line. */
class NewRepo extends Part {
  get line() { return this.main.locator('.home-repos > .index-line:last-of-type'); }
  get field() { return this.line.locator('.name-in'); }
  /** What is said when the name cannot be used: under it, or on the line of the one that has it. */
  get problem() { return this.main.locator('.home-repos').getByRole('alert').filter({visible: true}); }

  /** Write `name` on the line (what comes of it is the caller's to check). */
  async fill(name: string) {
    await this.app.rail.go('home');
    if (!await this.field.count()) await this.line.locator('.index-row').click();
    await this.field.fill(name);
    await this.field.press('Enter');
  }
  /** Make a repo: Forge opens its README. `template: 'C'`: C's files are then written into it, as someone would. */
  async make(name: string, o: {template?: 'C'} = {}) {
    await this.fill(name);
    await expect(this.app.forge.editor('README.md')).toBeVisible();
    await expect(this.app.forge.repoName).toHaveText(name);
    if (o.template !== 'C') return;
    const c = new Map(TEMPLATES.find((t) => t.id === 'c')!.files as [string, string][]);
    await this.app.forge.write('src/main.c', c.get('src/main.c')!);
    await this.app.forge.write('Makefile', c.get('Makefile')!.replaceAll('{name}', name));
  }
  /** Its README on the paper: where it opens, or where it was left. */
  async openInForge() { await expect(this.app.forge.repoName).toHaveText(/\S/); await this.app.forge.show('README.md'); }
}

/** Forge: a repo's files down the cover, the one in hand on the paper, the Prompt at its foot. */
class Forge extends Slip {
  get index() { return this.main.getByRole('navigation', {name: 'Files', exact: true}); }
  /** The repo's name over its files: pressed, the others. */
  get repoName() { return this.main.locator('.forge-place .index-name'); }
  get paper() { return this.main.locator('.forge-paper'); }
  /** The line of a file or a folder. */
  line(path: string) { return this.index.locator(`.index-line[data-path="${path}"]`); }
  file(path: string) { return this.line(path).locator('.index-row'); }
  /** The strokes at the index's foot: what is open. */
  get strokes() { return this.main.getByRole('group', {name: 'Open files'}).getByRole('button'); }
  editor(path: string) { return this.main.getByRole('textbox', {name: `Edit ${path}`, exact: true}); }

  /** Open `repo` from its name on Home. */
  async open(repo: string) {
    await this.app.rail.go('home');
    await this.app.home.repo(repo).click();
    await expect(this.repoName).toHaveText(repo);
  }
  /** Every folder down to `path` opened. */
  async unfold(path: string) {
    const parts = path.split('/').slice(0, -1);
    for (let i = 1; i <= parts.length; i++) {
      const dir = this.file(parts.slice(0, i).join('/'));
      await expect(dir).toBeVisible();
      if (await dir.getAttribute('aria-expanded') !== 'true') await dir.click();
    }
  }
  /** `path` on the paper. */
  async show(path: string) {
    if (!await this.editor(path).isVisible()) { await this.unfold(path); await this.file(path).click(); }
    await expect(this.editor(path)).toBeVisible();
  }
  /** What is said of a file's saving: nothing while it is simply saved. */
  fileState(path: string) { return this.main.locator(`.file-paper[data-path="${path}"] .file-head`).getByRole('status'); }
  /** `text` as the whole of `path`, left, which saves it. */
  async editFile(path: string, text: string) {
    await this.show(path);
    const editor = this.editor(path);
    await editor.fill(text);
    await editor.press('Control+s');
    await expect(this.fileState(path)).toBeHidden();
    await expect(editor).toHaveValue(text);
  }
  /** `path` made on the index's last line (its folders with it), and `text` written in it. */
  async write(path: string, text?: string) {
    await this.app.file.make(path);
    if (text !== undefined) await this.editFile(path, text);
  }

  selected(path: string) { return this.editor(path).evaluate((el: HTMLTextAreaElement) => el.value.slice(el.selectionStart, el.selectionEnd)); }
  /** The line the caret stands on, nothing selected; else what is otherwise. */
  lineChosen(path: string) {
    return this.editor(path).evaluate((el: HTMLTextAreaElement) => {
      const v = el.value, c = el.selectionStart, to = v.indexOf('\n', c);
      return el.selectionEnd !== c ? `selected: ${v.slice(c, el.selectionEnd)}` : v.slice(v.lastIndexOf('\n', c - 1) + 1, to < 0 ? v.length : to);
    });
  }

  get promptBox() { return this.main.locator('.shell:visible').getByRole('textbox', {name: 'Prompt', exact: true}).first(); }
  get prompt() { return this.main.locator('.shell:visible').first(); }
  promptSays(text: string | RegExp) { return this.prompt.getByRole('status').filter({hasText: text}); }
  async openPrompt() { await this.promptBox.focus(); }
  async backFromPrompt() { await this.promptBox.press('Escape'); await expect(this.promptBox).not.toBeFocused(); }
  /** The repo's shell started by writing at its line (a letter, taken back), until its own line shows. */
  async startPrompt(repo: string) {
    await this.openPrompt();
    await this.promptBox.press(' ');
    await this.promptBox.press('Backspace');
    await expect(this.prompt).toContainText(new RegExp(`${escape(repo)} \\$|Failed to start`), {timeout: 240_000});
    await expect(this.prompt).not.toContainText('Failed to start');
  }
  /** `line` written at the Prompt and run. */
  async run(line: string) {
    await this.promptBox.fill(line);
    await this.promptBox.press('Enter');
    await expect(this.promptBox).toHaveValue('');
  }

  /** `text` written in `path` and not yet saved: the page's clock is held, and only `lookUntil` moves it on. */
  async writeOn(path: string, text: string) {
    await this.show(path);
    await this.page.clock.install();
    await this.page.clock.pauseAt(Date.now() + 2000);
    await this.editor(path).fill(text);
  }
  async writingDone() { await this.page.clock.resume(); }
  /** Look for what the Remote has until `what` shows, the held clock stepped on a little, never as far as a save. */
  async lookUntil(what: Locator) {
    await expect(async () => {
      await this.app.comeBack();
      await this.page.clock.runFor(20);
      await expect(what).toBeVisible({timeout: 500});
    }).toPass({timeout: 15_000});
  }
  /** What is asked when a file with words not yet saved was saved elsewhere. */
  get changedElsewhere() { return this.main.getByRole('group', {name: 'Saved elsewhere too'}); }
}

/** A repo's files, as the index has them. */
class Files extends Slip {
  /** The line `path` stands on, in `repo`, with its folders open. */
  async item(repo: string, path: string) {
    if (await this.page.locator('#page').getAttribute('data-place') !== 'forge' || await this.app.forge.repoName.textContent() !== repo) await this.app.forge.open(repo);
    await this.app.forge.unfold(path);
    await expect(this.app.forge.line(path)).toBeVisible();
    return this.app.forge.line(path);
  }
  async open(repo: string, path: string) { await this.item(repo, path); await this.app.forge.show(path); }
  /** A new file on the index's last line. */
  async make(path: string) {
    const last = this.app.forge.index.locator('.index-next');
    await last.locator('.index-row').click();
    await last.locator('.name-in').fill(path);
    await last.locator('.name-in').press('Enter');
    await expect(this.app.forge.editor(path)).toBeVisible();
  }
  async deeds(repo: string, path: string) { return this.of(await this.item(repo, path)); }
  /** `path` renamed on its own line to `name`. */
  async rename(repo: string, path: string, name: string) {
    await (await this.deeds(repo, path)).locator('[data-deed="rename"]').click();
    const field = this.app.forge.line(path).locator('.name-in');
    await field.fill(name);
    await field.press('Enter');
  }
  /** Gone at once; where its line stood, the way back. */
  async remove(repo: string, path: string) {
    await (await this.deeds(repo, path)).locator('[data-deed="delete"]').click();
    await expect(this.app.forge.index.getByText('Deleted')).toBeVisible();
  }
  /** As it was at the repo's last commit. */
  async revert(repo: string, path: string) { await (await this.deeds(repo, path)).locator('[data-deed="put-back"]').click(); }
  async revertable(repo: string, path: string) {
    const n = await (await this.deeds(repo, path)).locator('[data-deed="put-back"]').count();
    await this.page.keyboard.press('Escape');
    return n > 0;
  }
}

/** Git: the issues down the cover, the steps of the one in hand under it, and that one on the paper. */
class Git extends Slip {
  get index() { return this.main.getByRole('navigation', {name: 'Issues', exact: true}); }
  get repoName() { return this.main.locator('.git-index .index-name'); }
  get rows() { return this.index.locator('.index-row[data-at]'); }
  row(title: string) { return this.rows.filter({hasText: title}); }
  get paper() { return this.main.locator('.git-paper'); }
  get title() { return this.paper.locator('.git-head'); }
  get note() { return this.paper.locator('.git-note'); }
  get diff() { return this.paper.locator('.git-work .diff'); }
  get foot() { return this.main.locator('.desk-foot'); }
  get write_() { return this.main.locator('.git-room > .write'); }
  /** The key of a step to be done now. */
  step(name: string) { return this.index.locator('.git-step').getByRole('button', {name, exact: true}); }
  done(name: string) { return this.index.locator('.git-step.done', {hasText: name}); }

  async folder(repo: string) {
    await this.app.rail.go('git');
    await expect(this.repoName).toHaveText(/\S/);
    if (await this.repoName.textContent() === repo) return;
    await this.repoName.click();
    await this.line(repo).click();
    await expect(this.repoName).toHaveText(repo);
  }
  /** Away from the issue in hand, to `main`. */
  async main_() {
    const back = this.foot.getByRole('button', {name: 'Back to main', exact: true});
    if (await back.isVisible()) await back.click();
    await expect(this.title).toHaveText('main');
  }
  /** `title` in hand: pressed in the index, unless it is on the paper already (its own line is then not there). */
  async take(title: string) {
    await expect(this.title).toHaveText(/\S/);
    if (!(await this.title.textContent())!.includes(title)) await this.row(title).click();
    await expect(this.title).toContainText(title);
  }
  get newIssue() { return this.main.locator('.git-index > .index-next'); }
  /** An issue written in `repo`: its name where the heading stands, then its note. */
  async write(repo: string, title: string, note = '') {
    await this.folder(repo);
    await this.newIssue.click();
    await this.title.locator('.name-in').fill(title);
    await this.page.keyboard.press('Enter');
    await expect(this.row(title.replace(/^(?:Feat|Fix|Buy): /, ''))).toHaveAttribute('aria-current', 'true');
    if (!note) return;
    await this.note.fill(note);
    await this.note.press('Tab');
  }
  /** The issue in hand started, `edit` written in Forge, committed and submitted. */
  async handIn(...edits: {path: string; text: string}[]) {
    await this.step('Start').click();
    await expect(this.done('Start')).toBeVisible();
    await this.app.rail.go('forge');
    for (const e of edits) await this.app.forge.editFile(e.path, e.text);
    await this.app.rail.go('git');
    await this.step('Commit').click();
    await this.step('Submit').click();
    await expect(this.foot.getByRole('button', {name: 'Approve', exact: true})).toBeVisible();
  }
}

/** Search: the desk cleared, a line to write on, and what was found under it. */
class Search extends Part {
  get screen() { return this.page.locator('.search'); }
  get field() { return this.screen.getByRole('combobox'); }
  get rows() { return this.screen.getByRole('option'); }
  get said() { return this.screen.locator('.search-head'); }
  dot(place: Place) { return this.screen.locator(`.search-dot[data-to="${place}"]`); }
  async open() {
    if (!await this.screen.isVisible()) await this.page.keyboard.press('Control+k');
    await expect(this.field).toBeFocused();
  }
  async find(words: string) { await this.open(); await this.field.fill(words); }
  async close() { await this.page.keyboard.press('Escape'); await expect(this.screen).toBeHidden(); }
}

/** The Remote: what it keeps of one's own, in its parts. */
class Remote extends Slip {
  part(name: 'Repos' | 'Sign-in' | 'Devices' | 'Plan') { return this.main.getByRole('navigation', {name: 'Remote'}).getByRole('button', {name, exact: true}); }
  async open(name: 'Repos' | 'Sign-in' | 'Devices' | 'Plan') {
    await this.app.rail.go('remote');
    await this.part(name).click();
    await expect(this.part(name)).toHaveAttribute('aria-current', 'true');
  }
  get room() { return this.main.locator('.place-room'); }
  /** A repo's row on the paper. */
  repo(name: string) { return this.room.locator('.ledger-row', {has: this.page.getByRole('button', {name, exact: true})}).first(); }
  /** What can be done with `name`, of its row. */
  async deeds(name: string) { return this.of(this.repo(name)); }
  /** A plan to be on, by its name. */
  tier(name: string) { return this.room.locator('.tier').and(this.page.getByLabel(name, {exact: true})); }
  /** The one the account is on. */
  get plan() { return this.room.locator('.ledger'); }
  /** Its name. */
  get on() { return this.plan.getByRole('heading', {level: 2}); }
  /** How the last trip to Stripe went. */
  get told() { return this.plan.getByRole('status'); }
  /** `name` bought: what it is, then on to Stripe's page. */
  async subscribe(name: string) {
    await this.open('Plan');
    await this.tier(name).getByRole('button', {name: 'Subscribe'}).click();
    await this.tier(name).getByRole('button', {name: 'Go on to pay'}).click();
  }
}

/** Runtime: what this device keeps and runs. */
class Runtime extends Slip {
  part(name: 'Storage' | 'Environments' | 'Dotfiles' | 'Agent') { return this.main.locator('.place-index').getByRole('button', {name, exact: true}); }
  async open(name: 'Storage' | 'Environments' | 'Dotfiles' | 'Agent') {
    await this.app.rail.go('runtime');
    await this.part(name).click();
    await expect(this.part(name)).toHaveAttribute('aria-current', 'true');
  }
  get room() { return this.main.locator('.place-room'); }
  repo(name: string) { return this.room.locator('.ledger-row', {has: this.page.getByRole('button', {name, exact: true})}).first(); }
  async deeds(name: string) { return this.of(this.repo(name)); }
  get running() { return this.main.getByRole('list', {name: 'Running', exact: true}); }
  async stopPrompts() {
    await this.open('Storage');
    const stop = this.running.getByRole('button', {name: /^Stop/});
    await expect(stop.first()).toBeVisible();
    while (await stop.count()) await stop.first().click();
  }
}

/** Inbox: the people down the cover, the talk with one of them on slips. */
class Inbox extends Slip {
  get index() { return this.main.getByRole('navigation', {name: 'Conversations'}); }
  conversation(who: string) { return this.index.locator('.index-row', {hasText: who}); }
  get newMessage() { return this.index.locator('.index-next'); }
  get recipient() { return this.main.getByRole('textbox', {name: 'To', exact: true}); }
  get message() { return this.main.locator('.write textarea'); }
  get head() { return this.main.locator('.letters-head'); }
  get letters() { return this.main.locator('.letters'); }
  /** The Inbox with one's own name in it, ready to write. */
  async named() {
    await this.app.rail.go('inbox');
    await expect(this.newMessage).toBeVisible();
  }
  async begin(to: string) {
    await this.named();
    await this.newMessage.click();
    await this.recipient.fill(to);
    await this.recipient.press('Enter');
    await expect(this.message).toBeVisible();
  }
  async send(text: string) {
    await this.message.fill(text);
    await this.message.press('Control+Enter');
    await expect(this.letters.getByText(text)).toBeVisible();
  }
  async writeTo(to: string, text: string) { await this.begin(to); await this.send(text); }
}

/** Server: its threads down the cover, the one in hand as days of talk, what is to do beside it. */
class Server extends Slip {
  get index() { return this.main.getByRole('navigation', {name: 'Threads', exact: true}); }
  get name() { return this.main.locator('.server-work .index-name'); }
  thread(name: string) { return this.index.locator('.index-row', {hasText: new RegExp(`^${escape(name)}`)}); }
  get head() { return this.main.locator('.room-head'); }
  get talk() { return this.main.locator('.talk'); }
  post_(text: string) { return this.talk.locator('.talk-post', {hasText: text}); }
  get write() { return this.main.locator('.write textarea'); }
  /** What is to do in the thread. */
  get toDo() { return this.main.locator('.to-do'); }
  get beside() { return this.main.locator('.room-beside'); }

  async open() { await this.app.rail.go('server'); await expect(this.index).toBeVisible(); }
  async make(name: string) {
    await this.open();
    const field = this.head.locator('.name-in');
    if (!await field.isVisible()) { await this.name.click(); await this.line('New server…').click(); }
    await field.fill(name);
    await field.press('Enter');
    await expect(this.name).toHaveText(name);
  }
  async choose(name: string) { await this.name.click(); await this.line(name).click(); await expect(this.name).toHaveText(name); }
  async go(thread: string) { await this.thread(thread).click(); await expect(this.head).toHaveText(thread); }
  async makeThread(name: string) {
    await this.index.locator('.index-next').click();
    await this.head.locator('.name-in').fill(name);
    await this.page.keyboard.press('Enter');
    await expect(this.thread(name)).toHaveAttribute('aria-current', 'true');
  }
  async members() { await this.name.click(); await this.slip.locator('[data-deed="members"]').click(); }
  async add(who: string) {
    await this.members();
    await this.main.getByRole('button', {name: 'Add someone…'}).click();
    await this.main.getByRole('textbox', {name: 'Username or invite code'}).fill(who);
    await this.page.keyboard.press('Enter');
  }
  async post(text: string) {
    await this.write.fill(text);
    await this.write.press('Control+Enter');
    await expect(this.post_(text)).toBeVisible();
  }
}

/**
 * Stripe, as the Remote with the plan has it (why/shipto/remote/plan/devbilling.ts, its stand-in in test mode): Checkout's card
 * form, the 3-D Secure step, and the customer portal, found as a person finds them there.
 */
class Stripe extends Part {
  /** The card's number, and what is said under the card's fields. */
  get number() { return this.page.getByRole('textbox', {name: 'Card number'}); }
  get cardSays() { return this.page.getByRole('group', {name: 'Card information'}).getByRole('alert'); }

  /** Pay with `card` (one of Stripe's test cards): the card, its expiry and CVC, the cardholder, the country, then `deed` (Subscribe in Checkout). */
  async pay(card: string, deed = 'Subscribe') {
    await this.number.fill(card);
    await this.page.getByRole('textbox', {name: 'Expiration'}).fill('12 / 34');
    await this.page.getByRole('textbox', {name: 'CVC'}).fill('123');
    await this.page.getByRole('textbox', {name: 'Cardholder name'}).fill(this.app.person || 'Ada');
    await this.page.getByRole('combobox', {name: 'Country or region'}).selectOption('JP');
    await this.page.getByRole('button', {name: deed, exact: true}).click();
  }

  /** The 3-D Secure step a card asks for, answered Complete or Fail. */
  async secure(answer: 'Complete' | 'Fail') {
    await expect(this.page.getByRole('dialog', {name: '3D Secure 2 Test Page'})).toBeVisible();
    await this.page.getByRole('button', {name: answer, exact: true}).click();
  }

  /** The portal's subscription, as its page says it. */
  get subscription() { return this.page.getByRole('region', {name: 'Current subscription'}); }
}
