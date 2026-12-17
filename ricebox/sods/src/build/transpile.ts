import {createRequire} from 'node:module';

const load = createRequire(new URL('./tools/package.json', import.meta.url));
const {devDependencies} = load('./package.json') as {devDependencies: {esbuild: string}};

export async function transpileModule(source: string, filename: string): Promise<string> {
  let esbuild: typeof import('esbuild');
  try {
    esbuild = load('esbuild') as typeof import('esbuild');
  } catch (cause) {
    throw new Error('Install the locked Sods build tools: npm ci --prefix ricebox/sods/src/build/tools --ignore-scripts --include=optional', {cause});
  }
  if (esbuild.version !== devDependencies.esbuild) {
    throw new Error(`Sods requires esbuild ${devDependencies.esbuild}, got ${esbuild.version}. Install the locked Sods build tools.`);
  }
  const result = await esbuild.transform(source, {
    sourcefile: filename,
    loader: 'ts',
    format: 'esm',
    target: 'es2022',
    tsconfigRaw: {compilerOptions: {verbatimModuleSyntax: true}},
  });
  if (result.warnings.length) {
    throw new Error((await esbuild.formatMessages(result.warnings, {kind: 'warning'})).join('\n'));
  }
  return result.code;
}
