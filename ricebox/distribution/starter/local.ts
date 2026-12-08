// The installed command uses its own pinned host runtime and only local files.
import {spawn} from 'node:child_process';
import {lstatSync, readFileSync, realpathSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {sha256} from '../host/node/hash.ts';
import {readPayload, type OwnedFile} from '../format/standalone-manifest.ts';
import {authoredPlan} from './plan.ts';
import {stagePlan} from './stage.ts';

const usage = 'Usage: ricebox [DIRECTORY]\n       ricebox --version\n       ricebox --help\n\nOpen the local Ricebox terminal. DIRECTORY is where optional ricebox.json is read.\n';
const payload = fileURLToPath(new URL('../../../../', import.meta.url));
const json = (file: string) => JSON.parse(readFileSync(file, 'utf8')) as unknown;

function open(url: string): Promise<void> {
  return new Promise((done, fail) => {
    const child = spawn('xdg-open', [url], {stdio: 'ignore'});
    child.once('error', error => fail(new Error('Could not open the local browser: ' + error.message)));
    child.once('exit', status => status === 0 ? done() : fail(new Error('The local browser did not open.')));
  });
}

function protectedFile(name: string): string {
  const parts = name.split('/');
  let file = payload;
  for (let i = 0; i < parts.length; i++) {
    file = join(file, parts[i]!);
    const stat = lstatSync(file, {throwIfNoEntry: false});
    if (!(i === parts.length - 1 ? stat?.isFile() : stat?.isDirectory())) {
      throw new Error('Missing or non-regular packaged asset: ' + name);
    }
  }
  return file;
}

async function main(args: string[]): Promise<void> {
  if (args.length === 1 && args[0] === '--help') { process.stdout.write(usage); return; }
  if (args.length > 1 || (args[0]?.startsWith('-') && args[0] !== '--version')) throw new Error(usage.trim());
  const manifest = readPayload(json(protectedFile('manifest.json')));
  if (args[0] === '--version') {
    console.log(`Ricebox ${manifest.version}\nRoot SHA-256: ${manifest.guest.rootSha256}\nIndex SHA-256: ${manifest.guest.indexSha256}`);
    return;
  }
  const asked = resolve(args[0] ?? '.');
  const directory = realpathSync(asked);
  if (!lstatSync(directory).isDirectory()) throw new Error('Not a local workspace directory: ' + asked);
  const configuration = join(directory, 'ricebox.json');
  const stat = lstatSync(configuration, {throwIfNoEntry: false});
  if (stat && (!stat.isFile() || stat.size > 65536)) throw new Error('ricebox.json must be a regular local file of at most 64 KiB.');
  const locked = {directory: join(payload, manifest.guest.directory),
    webrootSha256: manifest.guest.webrootSha256, mukSha256: manifest.guest.mukSha256};
  const declaration = stat ? json(configuration) : {};
  const guest = (declaration as {guest?: unknown} | null)?.guest;
  if (guest && typeof guest === 'object' && 'directory' in guest) {
    throw new Error('ricebox.json cannot select another guest directory in a standalone bundle.');
  }
  const plan = authoredPlan(declaration, locked);
  if (plan.guest.webrootSha256 !== locked.webrootSha256 || plan.guest.mukSha256 !== locked.mukSha256) {
    throw new Error('ricebox.json does not match the bundled guest pins. An installed bundle never acquires another guest.');
  }
  const bulkPins = new Map<string, OwnedFile>();
  for (const asset of manifest.files) {
    const file = protectedFile(asset.file);
    if (/^guest\/(?:packs\/[0-9a-f]{64}\.pack|blobs\/[0-9a-f]{64}\.bin)$/.test(asset.file)) {
      // The visitor verifies and stages the same byte snapshot.
      bulkPins.set(asset.file.slice('guest/'.length), asset);
      continue;
    }
    if (lstatSync(file).size !== asset.size || sha256(readFileSync(file)) !== asset.sha256) {
      throw new Error('Corrupt packaged asset: ' + asset.file);
    }
  }
  const about = json(protectedFile('guest/webroot.json')) as {name: string; version: string; sha256: string; index: {sha256: string}};
  if (about.name !== 'ricebox' || about.version !== manifest.version || about.sha256 !== manifest.guest.rootSha256 ||
      about.index?.sha256 !== manifest.guest.indexSha256) throw new Error('Inconsistent packaged guest identity.');
  const controller = new AbortController();
  const stop = () => controller.abort();
  process.once('SIGINT', stop);
  process.once('SIGTERM', stop);
  try {
    await stagePlan({...plan, guest: locked, bundled: true}, controller.signal, {ready: open, bulkPins});
  } finally {
    process.off('SIGINT', stop);
    process.off('SIGTERM', stop);
  }
}

main(process.argv.slice(2)).catch(error => {
  console.error('ricebox: ' + (error instanceof Error ? error.message : String(error)));
  process.exitCode = 1;
});
