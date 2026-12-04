import {build} from 'esbuild';
import {mkdirSync, writeFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {sha256} from '../host/node/hash.ts';
import {packedSystemWorker, packedSystemWorkerPin} from '../format/system-prompt-route.ts';

const entry = 'ricebox/distribution/runtime/prompt-system-worker.ts';
const inputs = /^ricebox\/(?:distribution\/(?:runtime\/prompt-system-(?:worker|session|control)\.ts|format\/system-prompt-route\.ts)|sods\/system\/(?:[a-z-]+|execution\/[a-z-]+)\.mjs)$/;

/** Emit a single system-only ESM; TS Linux assets and secondary Workers are
 * not part of this package's published system owner. */
export async function packagePromptSystemWorker(repository: string, out: string): Promise<void> {
  const result = await build({absWorkingDir: repository, entryPoints: [entry],
    outfile: 'prompt-system-worker.js', bundle: true, format: 'esm', platform: 'browser',
    target: 'es2022', legalComments: 'none', write: false, metafile: true});
  const output = Object.values(result.metafile?.outputs ?? {});
  const sources = Object.keys(result.metafile?.inputs ?? {});
  if (result.outputFiles?.length !== 1 || output.length !== 1 ||
      output[0]!.imports.length || !sources.includes('ricebox/sods/system/linux.mjs') ||
      sources.some(name => !inputs.test(name))) throw new Error('Unexpected system Prompt Worker dependency');
  const bytes = result.outputFiles[0]!.contents;
  const asset = join(out, 'ricebox', packedSystemWorker);
  mkdirSync(dirname(asset), {recursive: true});
  writeFileSync(asset, bytes, {flag: 'wx'});
  writeFileSync(join(out, 'ricebox', packedSystemWorkerPin), sha256(Buffer.from(bytes)) + '\n', {flag: 'wx'});
}
