import {execFileSync} from 'node:child_process';
import {readFile, writeFile} from 'node:fs/promises';
import {transpileModule} from '../../src/build/transpile.ts';
import {join} from 'node:path';

export const sourceRoot = new URL('../../', import.meta.url);

export interface PackageManifest {
  name: string;
  version: string;
  files: readonly string[];
}

export async function packageManifest(): Promise<PackageManifest> {
  return JSON.parse(await readFile(new URL('package.json', sourceRoot), 'utf8'));
}

export async function installArchive(
  archive: string, directory: string, npmCache: string,
  {timeout = 15_000, lock = true}: {timeout?: number; lock?: boolean} = {},
): Promise<void> {
  await writeFile(join(directory, 'package.json'), '{"private":true,"type":"module"}\n');
  execFileSync('npm', [
    'install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund',
    ...(lock ? [] : ['--package-lock=false']),
    archive,
  ], {cwd: directory, env: {...process.env, npm_config_cache: npmCache}, timeout, stdio: 'pipe'});
}

export async function stageConsumer(
  name: 'consumer' | 'acknowledged-consumer', directory: string,
): Promise<string> {
  // The child runs with type stripping disabled: the runtime must be usable
  // from installed JavaScript, regardless of how the test is authored.
  const source = await readFile(new URL(name + '.ts', import.meta.url), 'utf8');
  const entry = join(directory, name + '.mjs');
  await writeFile(entry, await transpileModule(source, name + '.ts'));
  return entry;
}
