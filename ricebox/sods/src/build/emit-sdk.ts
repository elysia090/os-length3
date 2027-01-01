/** Build the canonical SDK's TypeScript into Node/browser-neutral ESM.
 * The output locations are distribution paths, never authored source. */
import {randomUUID} from 'node:crypto';
import {mkdir, readFile, rename, rm, writeFile} from 'node:fs/promises';
import {transpileModule} from './transpile.ts';
import {dirname, join, posix, resolve} from 'node:path';

const regular = [
  'bytes', 'devices', 'engine', 'files', 'image', 'index', 'input', 'launch', 'learning', 'linked', 'live', 'machine',
  'mapped-memory', 'mapped', 'tree', 'turn', 'work', 'write-ticket', 'userspace',
] as const;
const optional = 'acknowledged-output';
const relativeSpecifier = new RegExp(String.raw`(\b(?:import|from)\s*)(['"])\./([a-z][a-z-]*)\.ts\2`, 'g');

export function sdkOutputFiles(acknowledged: boolean): readonly string[] {
  return names(acknowledged).map(output);
}

export async function emitSdk(source: string, destination: string, acknowledged: boolean): Promise<void> {
  for (const name of names(acknowledged)) {
    const original = join(source, 'src', 'sdk', name + '.ts');
    const file = output(name), path = join(destination, file);
    const authored = await readFile(original, 'utf8');
    const javascript = (await transpileModule(authored, original)).replace(
      relativeSpecifier,
      (_, prefix: string, quote: string, imported: string) => {
        if (!names(acknowledged).some(module => module === imported))
          throw new Error(`Unknown SDK dependency: ${original} → ${imported}`);
        const relative = posix.relative(posix.dirname(file), output(imported));
        return prefix + quote + './' + relative + quote;
      },
    );
    await mkdir(dirname(path), {recursive: true});
    const temp = path + '.' + randomUUID();
    try {
      await writeFile(temp, '// Generated from Sods TypeScript. Do not edit.\n' + javascript);
      await rename(temp, path);
    } finally {
      await rm(temp, {force: true});
    }
  }
}

function names(acknowledged: boolean) { return acknowledged ? [...regular, optional] : regular; }
function output(name: string) { return name === 'userspace' ? 'userspace.mjs' : 'src/' + name + '.mjs'; }

if (import.meta.main) {
  const [root, mode] = process.argv.slice(2);
  if (!root || (mode !== undefined && mode !== '--clean')) throw new Error('usage: emit-sdk.ts SOURCE [--clean]');
  const path = resolve(root);
  if (mode === '--clean') {
    for (const file of sdkOutputFiles(true)) await rm(join(path, file), {force: true});
  } else {
    await emitSdk(path, path, true);
  }
}
