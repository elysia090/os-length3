// One offline browser producer, used by any site that exposes the published
// owner. Node/dev still use the ordinary TypeScript/JavaScript module entries.
import {readFileSync, lstatSync, mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join, posix, resolve} from 'node:path';
import {build, type BuildOptions, type Metafile} from 'esbuild';
import {browserWorkerURLs, packageTypeScript} from '../../toolchain/package-typescript.ts';
import {sha256} from '../host/node/hash.ts';
import {packedSystemWorker, packedSystemWorkerPin} from '../format/system-prompt-route.ts';
import {cpuModulePath, packedWorker, packedWorkerManifest, publishedCpuPath, publishedWorkerPath, workerAssets} from '../format/worker-route.ts';

const relative = (asset: string) => asset.slice(workerAssets.length);
const worker = relative(publishedWorkerPath), cpu = relative(publishedCpuPath);
const remote = 'tslinux/kernel/remote.js';
const cache = 'distribution/runtime/asset-cache.js';
const host = 'sods/runtime/host.js';
const inlineCacheClients = ['distribution/runtime/deployed-code.js', 'distribution/runtime/published-activation.js'];
const browserCode = /^(?:distribution\/(?:format|runtime)|sods\/runtime|tslinux)(?:\/[a-z0-9-]+)*\/[a-z0-9.-]+\.js$/;

function replaceOnce(source: string, before: string, after: string): string {
  const at = source.indexOf(before);
  if (at < 0 || source.indexOf(before, at + before.length) >= 0) throw new Error('Unexpected published Worker relocation: ' + before);
  return source.slice(0, at) + after + source.slice(at + before.length);
}

function checkedSource(path: string) {
  if (!path.startsWith('ricebox/') || !path.endsWith('.ts') ||
      !browserCode.test(path.slice('ricebox/'.length, -3) + '.js') ||
      /\/test\/|\.(?:test|spec)\.ts$/.test(path)) throw new Error('Outside published Worker source graph: ' + path);
}

type Compiled = Awaited<ReturnType<typeof compile>>;
async function compile(out: string) {
  const directory = resolve(out, 'ricebox');
  const read = (name: string) => {
    if (!browserCode.test(name)) throw new Error('Unexpected published Worker module: ' + name);
    const file = join(directory, name);
    if (!lstatSync(file).isFile()) throw new Error('Published Worker module is not a regular file: ' + name);
    return readFileSync(file);
  };
  const config = {
    absWorkingDir: directory, bundle: true, format: 'esm', platform: 'browser', target: 'es2022',
    write: false, splitting: false, minify: false, treeShaking: false, legalComments: 'none',
    metafile: true, allowOverwrite: true, external: ['node:worker_threads'],
  } satisfies BuildOptions;
  // Only remote.js changes URL base in the browser build. The Node branch
  // never runs here, but its relative target remains the original one too.
  const oldRemote = read(remote).toString('utf8');
  const targetAt = (path: string) => posix.relative(posix.dirname(worker), path);
  const rebased = replaceOnce(replaceOnce(oldRemote,
    "new URL('./cpu.js', here)", "new URL('" + targetAt(cpu) + "', here)"),
    "new URL('./cpu.js', import.meta.url)", "new URL('" + targetAt(cpu) + "', import.meta.url)");
  const owner = await build({...config, entryPoints: [worker], outfile: worker, plugins: [{
    name: 'published-worker-urls',
    setup(builder) {
      builder.onLoad({filter: /kernel\/remote\.js$/}, ({path}) => path === join(directory, remote)
        ? {contents: rebased, loader: 'js', resolveDir: dirname(path)} : undefined);
    },
  }]});
  // Retain the *existing*, unbundled CPU artifact and its exact closure.
  // esbuild's parse graph is useful evidence; its CPU output is not served.
  const child = await build({...config, entryPoints: [cpu], outfile: cpu});
  return {owner, child, read};
}

function checkGraph(metafile: Metafile, read: Compiled['read'], main: boolean) {
  const names = Object.keys(metafile.inputs).sort();
  const clientNames: string[] = [];
  for (const name of names) {
    const info = metafile.inputs[name]!;
    if (!(main ? browserCode.test(name) : cpuModulePath.test(workerAssets + name))) {
      throw new Error('Unexpected published Worker input: ' + name);
    }
    const source = read(name).toString('utf8');
    const edges = browserWorkerURLs(source, name);
    const expected = main && name === remote ? ['./cpu.js'] : main && name === cache ? ['./check.worker.js'] : [];
    if (JSON.stringify(edges) !== JSON.stringify(expected)) throw new Error('Unexpected child Worker in ' + name);
    const urlCount = [...source.matchAll(/\bimport\.meta\.url\b/g)].length;
    if (urlCount !== (main && name === remote ? 2 : main && name === cache ? 1 : 0)) {
      throw new Error('Unaudited import.meta.url in ' + name);
    }
    const imports = [...source.matchAll(/\bimport\s*\(\s*(['"])([^'"\n]+)\1\s*\)/g)];
    if (imports.length !== [...source.matchAll(/\bimport\s*\(/g)].length) throw new Error('Untracked import in ' + name);
    for (const edge of info.imports) {
      if (edge.external && !(name === host && edge.path === 'node:worker_threads' && edge.kind === 'dynamic-import')) {
        throw new Error('Unexpected external browser dependency: ' + edge.path);
      }
      if (main && edge.path === cache) {
        clientNames.push(name);
        // The published profile never starts the earlier auxiliary checker.
        // This is the fixed argument at both current, syntactically direct calls.
        const calls = [...source.matchAll(/\bcreateAssetCache\(\{([^{}]*)\}\)/g)];
        if (calls.length !== 1 || !/(?:^|,)\s*inlineCheck:\s*true(?:\s*,|\s*$)/.test(calls[0]![1]!)) {
          throw new Error('Published Worker cache must use the inline checker: ' + name);
        }
      }
    }
  }
  if (main) {
    if (!names.includes(remote) || JSON.stringify(clientNames) !== JSON.stringify(inlineCacheClients) ||
        !/if \(inlineCheck\) return null;[\s\S]*?new Worker\(new URL\('\.\/check\.worker\.js'/.test(read(cache).toString('utf8'))) {
      throw new Error('Unexpected checker reachability in published Worker');
    }
  }
  return names;
}

/** Return the same bytes/paths irrespective of the embedding product.
 * The optional package input avoids compiling a second time for npm. */
export async function buildPublishedWorker(repository: string, compiledPackage?: string): Promise<ReadonlyMap<string, Buffer>> {
  const temporary = compiledPackage === undefined ? mkdtempSync(join(tmpdir(), 'ricebox-worker-')) : undefined;
  try {
    if (temporary) {
      const tsPath = (file: string) => 'ricebox/' + file.slice(0, -3) + '.ts';
      packageTypeScript(repository, temporary, [tsPath(worker), tsPath(cpu)], checkedSource);
    }
    const {owner, child, read} = await compile(compiledPackage ?? temporary!);
    checkGraph(owner.metafile, read, true);
    const childPaths = checkGraph(child.metafile, read, false);
    const output = Object.values(owner.metafile.outputs);
    if (owner.outputFiles.length !== 1 || output.length !== 1 ||
        output[0]!.imports.some(edge => !edge.external || edge.path !== 'node:worker_threads' || edge.kind !== 'dynamic-import') ||
        !childPaths.includes(cpu)) throw new Error('Published Worker must have one self-contained ESM entry and its separate CPU owner');
    return new Map([[publishedWorkerPath, Buffer.from(owner.outputFiles[0]!.contents)],
      ...childPaths.map(path => [workerAssets + path, read(path)] as const)]);
  } finally { if (temporary) rmSync(temporary, {recursive: true, force: true}); }
}

/** Stamp the package with the verified assets, not an executable build tool
 * or a runtime dependency on esbuild. CPU files have already been copied. */
export function packagePublishedWorker(packageRoot: string, assets: ReadonlyMap<string, Buffer>): void {
  const out = join(packageRoot, 'ricebox');
  const bytes = assets.get(publishedWorkerPath);
  if (!bytes) throw new Error('Missing published Worker entry');
  for (const [path, body] of assets) if (path !== publishedWorkerPath && !body.equals(readFileSync(join(out, relative(path))))) {
    throw new Error('Packaged CPU Worker changed: ' + path);
  }
  writeFileSync(join(out, packedWorker), bytes, {flag: 'wx'});
  const manifest = join(out, packedWorkerManifest);
  mkdirSync(dirname(manifest), {recursive: true});
  writeFileSync(manifest, JSON.stringify({v: 1, files: [...assets].map(([path, body]) =>
    ({path, size: body.length, sha256: sha256(body)}))}) + '\n', {flag: 'wx'});
}

const systemEntry = 'ricebox/distribution/runtime/prompt-system-worker.ts';
const systemInputs = /^ricebox\/(?:distribution\/(?:runtime\/prompt-system-(?:worker|session|control|workspace)\.ts|format\/system-prompt-route\.ts)|sods\/system\/(?:[a-z-]+|execution\/[a-z-]+)\.mjs)$/;

/** Emit a single system-only ESM; TS Linux assets and secondary Workers are
 * not part of this package's published system owner. */
export async function buildSystemPromptWorker(repository: string): Promise<Buffer> {
  const result = await build({absWorkingDir: repository, entryPoints: [systemEntry],
    outfile: 'prompt-system-worker.js', bundle: true, format: 'esm', platform: 'browser',
    target: 'es2022', legalComments: 'none', write: false, metafile: true});
  const output = Object.values(result.metafile?.outputs ?? {});
  const sources = Object.keys(result.metafile?.inputs ?? {});
  if (result.outputFiles?.length !== 1 || output.length !== 1 ||
      output[0]!.imports.length || !sources.includes('ricebox/sods/system/index.mjs') ||
      sources.some(name => !systemInputs.test(name))) throw new Error('Unexpected system Prompt Worker dependency');
  return Buffer.from(result.outputFiles[0]!.contents);
}

export async function packagePromptSystemWorker(repository: string, out: string): Promise<void> {
  const bytes = await buildSystemPromptWorker(repository);
  const asset = join(out, 'ricebox', packedSystemWorker);
  mkdirSync(dirname(asset), {recursive: true});
  writeFileSync(asset, bytes, {flag: 'wx'});
  writeFileSync(join(out, 'ricebox', packedSystemWorkerPin), sha256(bytes) + '\n', {flag: 'wx'});
}
