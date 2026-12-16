// Bind the fresh consumer to the archive that passed the package build. Its
// digest is build-specific: a different checkout can keep the same npm version.
import {createHash} from 'node:crypto';
import {mkdir, readFile, writeFile} from 'node:fs/promises';
import {join, resolve} from 'node:path';
import {sourceRoot, type PackageManifest} from './support.ts';

type DependencyField = 'dependencies' | 'optionalDependencies' | 'peerDependencies' |
  'bundledDependencies' | 'bundleDependencies';
type Manifest = PackageManifest & Partial<Record<DependencyField, true | Record<string, unknown>>>;
const fields: DependencyField[] =
  ['dependencies', 'optionalDependencies', 'peerDependencies', 'bundledDependencies', 'bundleDependencies'];
const [, , build, destination] = process.argv;
if (!build || !destination) throw new Error('supply a build directory and a fresh consumer path');
const metadata: Manifest = JSON.parse(await readFile(new URL('package.json', sourceRoot), 'utf8'));
const {name, version} = metadata;
for (const field of fields) {
  if (metadata[field] === true || Object.keys(metadata[field] ?? {}).length) throw new Error('the offline consumer needs a lock for ' + field);
}
const archive = resolve(build, name + '-' + version + '.tgz');
// npm file specifications are not URL-decoded consistently. Keep both the
// lock and its immutable input relative to the consumer, whatever its path.
const bytes = await readFile(archive);
const source = 'file:sods.tgz';
const integrity = 'sha512-' + createHash('sha512').update(bytes).digest('base64');
const dependencies = {[name]: source};
const consumer = {private: true, dependencies};
const lock = {
  lockfileVersion: 3, requires: true,
  packages: {'': {dependencies}, ['node_modules/' + name]: {version, resolved: source, integrity}},
};
await mkdir(destination, {recursive: true});
await writeFile(join(destination, 'sods.tgz'), bytes);
await writeFile(join(destination, 'package.json'), JSON.stringify(consumer) + '\n');
await writeFile(join(destination, 'package-lock.json'), JSON.stringify(lock) + '\n');
