// Only stage an explicitly trusted prepared environment. No acquisition, execution or publishing.
import {sha256} from '../host/node/hash.ts';
import {constants, copyFileSync, closeSync, linkSync, lstatSync, openSync, readSync, readFileSync, realpathSync, mkdirSync, mkdtempSync, rmSync, unlinkSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {basename, dirname, join, resolve} from 'node:path';
import {browserModules} from '../deployment/assets.ts';
import {guestLinkPath, visitDistributionAssets} from '../deployment/local.ts';
import type {Index} from '../format/manifest.ts';
import type {OwnedFile} from '../format/standalone-manifest.ts';
import {buildPublishedNamespace, launchPublished} from '../deployment/indexed.ts';
import type {authoredPlan} from './plan.ts';

type StagePlan = ReturnType<typeof authoredPlan> & {bundled: boolean};
import {preview} from './preview.ts';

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

export async function stagePlan(plan: StagePlan, destination: string | AbortSignal,
  local?: {ready: (url: string) => Promise<void>; bulkPins?: ReadonlyMap<string, OwnedFile>}): Promise<void> {
  const root = plan.guest.directory;
  const target: {directory: string; out: string} | {directory: string; signal: AbortSignal} = typeof destination === 'string'
    ? outputLocation(resolve(destination)) : {directory: tmpdir(), signal: destination};
  if ('out' in target && lstatSync(target.out, {throwIfNoEntry: false})) throw new Error(`Output already exists: ${target.out}`);
  const pins = [['webroot.json', plan.guest.webrootSha256], ['muk.json', plan.guest.mukSha256]] as const;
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
    const {about, descriptor, index, maker} = visitDistributionAssets(root, {bulkPins: local?.bulkPins}, (path, bytes) => {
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
    } else {
      if (local) throw new Error('Standalone Ricebox requires the packaged indexed guest.');
      launch = {v: 1, generation: descriptor.sha256, makerSha256: maker.sha256, program};
    }
    store('ricebox-starter.json', Buffer.from(JSON.stringify({
      ...launch, writableHome: plan.bundled, terminal: plan.terminal,
    }) + '\n'));
    for (const [name, bytes] of browserModules({display: true, published: launch.v === 3})) store(name, bytes);
    const everyday = 'ricebox-js/everyday/src/surface.js';
    if (!files.has(everyday)) throw new Error('Everyday is missing from the browser package.');
    store('everyday.js', Buffer.from(`export * from ${JSON.stringify('./' + everyday)};\n`));
    const html = readFileSync(new URL('index.html', import.meta.url), 'utf8');
    // Keep the selected route and index in the staged document itself.
    // A missing or substituted no-store declaration cannot select v1.
    store('index.html', Buffer.from(launch.v === 3 && launch.activation ? html.replace('<meta charset="utf-8">',
      '<meta charset="utf-8">\n<meta id="ricebox-activation" content="' + launch.activation.sha256 + '">') : html));
    store('shell.css', readFileSync(new URL('shell.css', import.meta.url)));
    for (const name of ['distribution/starter/shell.js', 'distribution/starter/plan.js',
      'distribution/runtime/staged-worker.js', 'distribution/format/worker-route.js',
      'everyday/terminal/vt.js', 'everyday/terminal/vt-view.js']) {
      store('ricebox-js/' + name, readFileSync(new URL('../../' + name, import.meta.url)));
    }
    if (!ownsScratch()) throw new Error('Private staging directory changed.');
    if ('signal' in target) {
      await preview(scratch, files, target.signal, local?.ready);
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
