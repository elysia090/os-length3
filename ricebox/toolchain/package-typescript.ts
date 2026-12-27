// Build-time package compilation. Callers own entry points, allowed paths,
// package metadata and other assets; these compiler tools are not packaged.
import {execFileSync} from 'node:child_process';
import {stripTypeScriptTypes} from 'node:module';
import {readFileSync, mkdirSync, writeFileSync} from 'node:fs';
import {resolve, join, dirname, relative} from 'node:path';
import {fileURLToPath} from 'node:url';

// Node 24 supports transform; older @types/node describes only strip mode.
const transform = stripTypeScriptTypes as (source: string, options: {mode: 'strip' | 'transform'}) => string;

export function packageTypeScript(root: string, out: string, entries: readonly string[], check: (path: string) => void): number {
  const closure = new Map<string, {source: string; javascript: string}>();
  function visit(path: string): void {
    if (closure.has(path)) return;
    check(path);
    const source = readFileSync(join(root, path), 'utf8');
    closure.set(path, {source, javascript: transform(source, {mode: 'transform'})});
    // Includes type dependencies and Node/browser Worker URL literals.
    for (const match of source.matchAll(/['"](\.[^'"\n]+\.ts)['"]/g)) {
      visit(relative(root, resolve(root, dirname(path), match[1])));
    }
  }
  for (const entry of entries) visit(entry);
  for (const [path, {source, javascript}] of closure) {
    const destination = join(out, path);
    mkdirSync(dirname(destination), {recursive: true});
    writeFileSync(destination, source);
    writeFileSync(destination.slice(0, -3) + '.js', javascript.replace(/(['"])(\.[^'"\n]+)\.ts\1/g, '$1$2.js$1'));
  }
  return closure.size;
}

/** Stamp the native browser graph from Ricebox's already emitted JavaScript.
 * Only this compiler phase needs Node's experimental ESM parser enabled. */
export function packageBrowserManifest(out: string, entry: string, display: string): void {
  const webEntry = (path: string) => path.slice('ricebox/'.length).replace(/\.ts$/, '.js');
  const compiler = fileURLToPath(new URL('./package-browser-manifest.ts', import.meta.url));
  execFileSync(process.execPath, ['--experimental-vm-modules', compiler, out, webEntry(entry), webEntry(display)], {stdio: 'inherit'});
}

/** Audit literal child Worker edges in emitted source (never infer a computed URL). */
export function browserWorkerURLs(source: string, path: string): string[] {
  // Packaged browser code uses direct literal module Worker URLs; don't
  // silently guess a URL for qualified, bracketed, or aliased constructors.
  const direct = /\bnew\s+Worker\s*\(\s*new\s+URL\(\s*(['"])([^'"\n]+)\1\s*,\s*import\.meta\.url\s*\)\s*,\s*\{\s*type:\s*['"]module['"]\s*,?\s*\}\s*\)/g;
  const urls = [...source.matchAll(direct)].map(match => match[2]);
  let rest = source.replace(direct, '');

  // Allow the existing feature probe, the explicitly guarded Node adapter, and the host's own Worker (sods/runtime/host.ts),
  // which passes on the literal URL it is given at the one place that uses it.
  const allowed: Record<string, readonly string[]> = {
    'distribution/runtime/pretranslate.js': ['if (going || typeof Worker !== \'function\') return;'],
    'tslinux/kernel/remote.js': ['const NodeWorker = (await nodeThreads())?.Worker ?? null;',
      'import { Worker, began, canRunApart, mayWait, nodeThreads, steady } from \'../../sods/runtime/host.js\';'],
    'sods/runtime/host.js': ['export const Worker = class {', 'return new globalThis.Worker(url, options);',
      'if (!mayWait || globalThis.location?.hostname !== \'tauri.localhost\') return new globalThis.Worker(script, options);'],
  };
  const lines = allowed[path];
  if (lines) rest = rest.split('\n').filter(line => !lines.includes(line.trim())).join('\n');

  // Inert multiword diagnostic literals are not constructor references. Do
  // not strip arbitrary strings or exclude code inside template expressions.
  rest = rest.replace(/(\bnew (?:Error\(\s*|AggregateError\(\s*[\w$]+\s*,\s*)|^[\t ]*error:\s*)(['"])([^'"\n]+)\2(?=\s*[,)}])/gm,
    (whole: string, context: string, _quote: string, words: string) => words.includes(' ') ? context : whole);
  // This is a source convention, not data-flow analysis: computing a global
  // name that doesn't spell Worker (for example, from inputs) is unsupported.
  if (/\b(?:Worker|SharedWorker)\b/.test(rest)) {
    throw new Error(`ricebox: unsupported Worker reference in ${path}; use a direct literal module Worker URL`);
  }
  return urls;
}
