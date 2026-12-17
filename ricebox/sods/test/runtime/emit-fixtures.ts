/** Generate the six shared fixture implementations still read by separately
 * maintained JavaScript tests. The TypeScript aggregate imports their source
 * directly. These artifacts never enter the SDK package or Git. */
import {randomUUID} from 'node:crypto';
import {readFile, rename, rm, writeFile} from 'node:fs/promises';
import {transpileModule} from '../../src/build/transpile.ts';
import {dirname, relative, resolve} from 'node:path';
import {sdkOutputFiles} from '../../src/build/emit-sdk.ts';

const shared = [
  'support', 'native-oracle', 'mapped-support', 'branch-dag/direct-owner',
  'register-loop/shape', 'register-loop/counted-reference',
] as const;

const [source, mode] = process.argv.slice(2);
if (!source || (mode !== undefined && mode !== '--clean')) throw new Error('usage: emit-fixtures.ts SODS [--clean]');
const outputs = new Map<string, string>();
for (const path of sdkOutputFiles(true)) {
  const name = path.split('/').at(-1)!.replace(/\.mjs$/, '.ts');
  outputs.set(resolve(source, 'src/sdk', name), resolve(source, path));
}
for (const name of shared) {
  outputs.set(resolve(source, 'test/runtime', name + '.ts'), resolve(source, 'test/runtime', name + '.mjs'));
}
for (const name of shared) {
  const file = resolve(source, 'test/runtime', name + '.ts'), output = outputs.get(file)!;
  if (mode === '--clean') {
    await rm(output, {force: true});
    continue;
  }
  const javascript = '// Generated from the same typed test fixture. Do not edit.\n' +
    (await transpileModule(await readFile(file, 'utf8'), file)).replace(
      /(\b(?:import|from)\s*)(['"])(\.[^'"\n]+\.ts)\2/g,
      (_, prefix: string, quote: string, specifier: string) => {
        const path = outputs.get(resolve(dirname(file), specifier));
        if (!path) throw new Error(`No authored fixture output for ${specifier} in ${file}`);
        const name = relative(dirname(output), path);
        return prefix + quote + (name.startsWith('../') ? name : './' + name) + quote;
      },
    );
  let existing: string | undefined;
  try { existing = await readFile(output, 'utf8'); }
  catch (error) {
    if (!(error instanceof Error) || !('code' in error) || error.code !== 'ENOENT') throw error;
  }
  if (existing === javascript) continue;
  const temp = output + '.' + randomUUID();
  try {
    await writeFile(temp, javascript);
    await rename(temp, output);
  } finally {
    await rm(temp, {force: true});
  }
}
