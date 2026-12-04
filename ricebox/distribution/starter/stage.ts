#!/usr/bin/env node
// Only stage an explicitly trusted prepared environment. No acquisition, execution or publishing.
import {sha256} from '../host/node/hash.ts';
import {constants, copyFileSync, closeSync, linkSync, lstatSync, openSync, readSync, readFileSync, realpathSync, mkdirSync, mkdtempSync, rmSync, unlinkSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {basename, dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {parseArgs} from 'node:util';
import {browserModules, stageSystemRelease} from '../deployment/assets.ts';
import {guestLinkPath, visitDistributionAssets} from '../deployment/local.ts';
import type {Index} from '../format/manifest.ts';
import {buildPublishedNamespace, launchPublished} from '../deployment/indexed.ts';
import {authoredPlan} from './plan.ts';
import {systemActivationElement} from '../format/system-prompt-route.ts';
import {preview} from './preview.ts';

const usage = `Usage:
  ricebox-stage-shell [DECLARATION_JSON [NEW_SITE]]
  ricebox-stage-shell --preview [DECLARATION_JSON]

The starter uses the bundled Ricebox guest and writes ./ricebox-site. Add a
local ./ricebox.json to change terminal settings or choose another guest.
Preview serves a temporary site on loopback and removes it when stopped.

To use your own prepared guest in ./prepared:
{
  "guest": {
    "webrootSha256": "<trusted SHA-256 of webroot.json>",
    "mukSha256": "<trusted SHA-256 of muk.json>"
  }
}

The prepared directory defaults to ./prepared next to ricebox.json. The
terminal starts /bin/sh -i with an 80 by 24 grid. Set guest.directory or
terminal.argv, terminal.cols, terminal.rows, and terminal.autoStart to override.

For a real system-mode Linux capsule, use
{"guest":{"profile":"linux-system-v1","directory":"./capsule","releaseSha256":"<trusted SHA-256 of release.json>"}}
with a guest-owned Prompt init. The capsule chooses argv; terminal.cols,
terminal.rows and terminal.autoStart remain caller-controlled.`;

function readDeclaration(source: string, defaultGuest?: Parameters<typeof authoredPlan>[1]) {
  try {
    const plan = authoredPlan(JSON.parse(readFileSync(source, 'utf8')), defaultGuest);
    plan.guest.directory = resolve(dirname(source), plan.guest.directory);
    return plan;
  }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') throw new Error(`${source}: declaration not found. See --help for an example.`);
    throw new Error(`${source}: ${error instanceof Error ? error.message : String(error)}`);
  }
}

function starterPlan(config?: string) {
  const local = resolve(config ?? 'ricebox.json');
  const bundled = fileURLToPath(new URL('default/ricebox.json', import.meta.url));
  const supplied = lstatSync(bundled, {throwIfNoEntry: false}) && readDeclaration(bundled);
  const plan = !config && supplied && !lstatSync(local, {throwIfNoEntry: false})
    ? supplied : readDeclaration(local, supplied?.mode === 'package' ? supplied.guest : undefined);
  return {...plan, bundled: plan.guest.directory === supplied?.guest.directory};
}

/** Stage on the destination filesystem even when some parents are missing. */
function outputLocation(path: string) {
  let parent = dirname(path);
  const names = [basename(path)];
  while (!lstatSync(parent, {throwIfNoEntry: false})) {
    const above = dirname(parent);
    if (above === parent) throw new Error(`No existing parent directory for ${path}`);
    names.unshift(basename(parent));
    parent = above;
  }
  const directory = realpathSync(parent);
  return {directory, out: join(directory, ...names)};
}

function checkPin(name: string, bytes: Buffer, expected: string) {
  if (sha256(bytes) !== expected) {
    throw new Error(`${name} does not match the trusted release pin.`);
  }
}

/** Follow guest aliases in the authenticated index, never as host filesystem paths. */
function executable(index: Index, entry: string): string {
  const links = new Map(index.links.map(({path, target}) => [path, target]));
  let path = entry;
  for (let depth = 0; depth <= 40; depth++) {
    const parts = path.slice(1).split('/');
    let replaced = false;
    for (let i = 1; i <= parts.length; i++) {
      const alias = '/' + parts.slice(0, i).join('/');
      const link = links.get(alias);
      if (link === undefined) continue;
      if (typeof link !== 'string' || !link || link.includes('\0')) break;
      path = guestLinkPath(alias, link, parts.slice(i));
      replaced = true;
      break;
    }
    if (replaced) continue;
    if (index.files.some(file => file.path === path && file.size > 0 && (file.mode & 0o111))) return path;
    break;
  }
  throw new Error(`Guest terminal executable ${entry} is not present or executable in this prepared root. Set terminal.argv to an executable in that root.`);
}

async function stage(config: string | undefined, destination: string | AbortSignal) {
  const plan = starterPlan(config), root = plan.guest.directory;
  const target: {directory: string; out: string} | {directory: string; signal: AbortSignal} = typeof destination === 'string'
    ? outputLocation(resolve(destination)) : {directory: tmpdir(), signal: destination};
  if ('out' in target && lstatSync(target.out, {throwIfNoEntry: false})) throw new Error(`Output already exists: ${target.out}`);
  const pins = plan.mode === 'package'
    ? [['webroot.json', plan.guest.webrootSha256], ['muk.json', plan.guest.mukSha256]] as const : [];
  for (const [name, expected] of pins) {
    const path = join(root, name);
    if (!lstatSync(path).isFile()) throw new Error(`${name} is not a regular file.`);
    checkPin(name, readFileSync(path), expected);
  }
  // Store the verified bytes themselves, not paths back into the mutable input.
  const scratch = mkdtempSync(join(target.directory, '.ricebox-stage-'));
  const owner = lstatSync(scratch, {bigint: true});
  if (!owner.isDirectory()) throw new Error('Private staging directory is no longer a directory.');
  const ownsScratch = (): boolean => {
    const actual = lstatSync(scratch, {bigint: true, throwIfNoEntry: false});
    return !!actual?.isDirectory() && actual.dev === owner.dev && actual.ino === owner.ino;
  };
  try {
    const files = new Map<string, number>();
    const store = (name: string, bytes: Buffer) => {
      if (files.has(name)) return; // Repeated content addresses are still checked by the reader.
      const path = join(scratch, name);
      mkdirSync(dirname(path), {recursive: true});
      writeFileSync(path, bytes, {flag: 'wx'});
      files.set(name, bytes.length);
    };
    let identityMeta = '';
    if (plan.mode === 'system') {
      stageSystemRelease(root, plan.guest.releaseSha256, store);
      store('ricebox-starter.json', Buffer.from(JSON.stringify({
        v: 4, releaseSha256: plan.guest.releaseSha256, terminal: plan.terminal,
        ...(plan.guest.workspace && {workspace: plan.guest.workspace}),
      }) + '\n'));
      identityMeta = '<meta id="' + systemActivationElement + '" content="' + plan.guest.releaseSha256 + '"' +
        (plan.guest.workspace ? ' data-workspace="required"' : '') + '>';
    } else {
      const {about, descriptor, index, maker} = visitDistributionAssets(root, {}, (path, bytes) => {
        for (const [name, expected] of pins) if (path === `ricebox/${name}`) checkPin(name, bytes, expected);
        store(path, bytes);
      });
      const program = executable(index, plan.terminal.argv[0]!);
      let launch;
      if (index.execution) {
        const {namespace} = buildPublishedNamespace(about, index, (name, at, len) => {
          const fd = openSync(join(scratch, 'ricebox/packs', name), 'r');
          const target = Buffer.alloc(len);
          try { if (readSync(fd, target, 0, len, at) !== len) throw new Error('Incomplete verified pack table'); }
          finally { closeSync(fd); }
          return target;
        }, (name, bytes) => store('ricebox/' + name, bytes));
        launch = {v: 3, activation: await launchPublished(namespace, program, plan.terminal.argv[0]!,
          index.execution.programs.find(x => x.path === program) ?? null, name => readFileSync(join(scratch, 'ricebox', name)))};
        // These were offline producer inputs only. No old authority is served.
        for (const name of ['webroot.json','muk.json',descriptor.path]) {
          const path = 'ricebox/' + name;
          unlinkSync(join(scratch, path));
          files.delete(path);
        }
      } else launch = {v: 1, generation: descriptor.sha256, makerSha256: maker.sha256, program};
      store('ricebox-starter.json', Buffer.from(JSON.stringify({
        ...launch, writableHome: plan.bundled, terminal: plan.terminal,
      }) + '\n'));
      for (const [name, bytes] of browserModules({display: true, published: launch.v === 3})) store(name, bytes);
      const everyday = 'ricebox-js/everyday/src/surface.js';
      if (!files.has(everyday)) throw new Error('Everyday is missing from the browser package.');
      store('everyday.js', Buffer.from(`export * from ${JSON.stringify('./' + everyday)};\n`));
      if (launch.v === 3 && launch.activation)
        identityMeta = '<meta id="ricebox-activation" content="' + launch.activation.sha256 + '">';
    }
    const html = readFileSync(new URL('index.html', import.meta.url), 'utf8');
    // Keep the admitted profile and pin in the document. A missing or
    // substituted declaration cannot select another boot authority.
    store('index.html', Buffer.from(identityMeta
      ? html.replace('<meta charset="utf-8">', '<meta charset="utf-8">\n' + identityMeta) : html));
    store('shell.css', readFileSync(new URL('shell.css', import.meta.url)));
    for (const name of ['distribution/starter/shell.js', 'distribution/starter/plan.js',
      'distribution/runtime/staged-worker.js', 'distribution/runtime/system-prompt-client.js',
      'distribution/format/worker-route.js',
      'distribution/format/system-prompt-route.js',
      'everyday/terminal/vt.js', 'everyday/terminal/vt-view.js', 'everyday/terminal/raw-tty.js']) {
      store('ricebox-js/' + name, readFileSync(new URL('../../' + name, import.meta.url)));
    }
    if (!ownsScratch()) throw new Error('Private staging directory changed.');
    if ('signal' in target) {
      await preview(scratch, files, target.signal);
      return;
    }
    const {out} = target;
    // Link only from the private snapshot and claim the destination exclusively.
    const parent = dirname(out);
    mkdirSync(parent, {recursive: true});
    if (realpathSync(parent) !== parent) throw new Error('Output parent changed while staging.');
    mkdirSync(out);
    for (const name of files.keys()) {
      const source = join(scratch, name), target = join(out, name);
      mkdirSync(dirname(target), {recursive: true});
      try { linkSync(source, target); }
      catch (error) {
        if (!['EPERM', 'ENOSYS', 'ENOTSUP', 'EOPNOTSUPP', 'EXDEV'].includes((error as NodeJS.ErrnoException).code ?? '')) throw error;
        copyFileSync(source, target, constants.COPYFILE_EXCL);
        unlinkSync(source); // Copying need not retain a second copy of the rest of the site.
      }
    }
    console.log(`Ricebox terminal staged: ${out}`);
  } finally {
    if (ownsScratch()) rmSync(scratch, {recursive: true, force: true});
  }
}

try {
  const {values, positionals} = parseArgs({allowPositionals: true, options: {
    help: {type: 'boolean', short: 'h'}, preview: {type: 'boolean'},
  }});
  if (values.help) console.log(usage);
  else {
    const [config, destination, ...extra] = positionals;
    if (extra.length || (values.preview && destination !== undefined)) throw new Error(usage);
    if (!values.preview) await stage(config, destination ?? 'ricebox-site');
    else {
      const controller = new AbortController(), stop = () => controller.abort();
      process.once('SIGINT', stop);
      process.once('SIGTERM', stop);
      try { await stage(config, controller.signal); }
      finally { process.off('SIGINT', stop); process.off('SIGTERM', stop); }
    }
  }
} catch (error) {
  console.error(`ricebox-stage-shell: ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}
