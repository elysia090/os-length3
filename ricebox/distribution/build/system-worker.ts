// The Worker of a staged system site, as one file: it is served by its place in the site, beside no modules.
import {mkdirSync, writeFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {build} from 'esbuild';
import {sha256} from '../host/node/hash.ts';
import {packedSystemWorker, packedSystemWorkerPin} from '../format/system-prompt-route.ts';

const entry = 'ricebox/distribution/runtime/prompt-system-worker.ts';
const inputs = /^ricebox\/(?:distribution\/(?:runtime\/(?:prompt-system-(?:worker|session|control|workspace)|system-image)\.ts|format\/system-(?:prompt-route|release)\.ts)|sods\/src\/sdk\/[a-z-]+\.ts)$/;

export async function buildSystemPromptWorker(repository: string): Promise<Buffer> {
  const result = await build({absWorkingDir: repository, entryPoints: [entry],
    outfile: 'prompt-system-worker.js', bundle: true, format: 'esm', platform: 'browser',
    target: 'es2022', legalComments: 'none', write: false, metafile: true});
  const output = Object.values(result.metafile.outputs), sources = Object.keys(result.metafile.inputs);
  const other = sources.filter(name => !inputs.test(name));
  if (result.outputFiles.length !== 1 || output.length !== 1 || output[0]!.imports.length || other.length)
    throw new Error('Unexpected system Prompt Worker dependency: ' + other.join(' '));
  return Buffer.from(result.outputFiles[0]!.contents);
}

export async function packageSystemPromptWorker(repository: string, out: string): Promise<void> {
  const bytes = await buildSystemPromptWorker(repository);
  const asset = join(out, 'ricebox', packedSystemWorker);
  mkdirSync(dirname(asset), {recursive: true});
  writeFileSync(asset, bytes, {flag: 'wx'});
  writeFileSync(join(out, 'ricebox', packedSystemWorkerPin), sha256(bytes) + '\n', {flag: 'wx'});
}
