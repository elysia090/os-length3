// Invoked by the package compiler with Node's ESM parser, on emitted JavaScript.
// This is build tooling; it is not installed or run by the site-staging helper.
import {readFileSync, writeFileSync} from 'node:fs';
import {join, posix} from 'node:path';
import {SourceTextModule} from 'node:vm';
import {browserWorkerURLs} from './package-typescript.ts';

const [out, coreEntry, displayEntry] = process.argv.slice(2);


function closure(entry: string): string[] {
  const files = new Set<string>();
  function visit(path: string): void {
    if (files.has(path)) return;
    if (!/^(?:distribution\/(?:format|runtime)|sods\/runtime|tslinux|everyday\/src)(?:\/[a-z0-9-]+)*\/[a-z0-9.-]+\.js$/.test(path)) {
      throw new Error(`ricebox: unexpected browser module ${path}`);
    }
    files.add(path);
    const source = readFileSync(join(out, 'ricebox', path), 'utf8');
    const follow = (specifier: string): void => {
      if (!specifier.startsWith('./') && !specifier.startsWith('../')) throw new Error(`ricebox: non-relative browser module ${specifier} in ${path}`);
      visit(posix.join(posix.dirname(path), specifier));
    };
    const module = new SourceTextModule(source, {identifier: path});
    // Older Node 24 builds call this dependencySpecifiers.
    for (const specifier of module.moduleRequests?.map(request => request.specifier) ?? module.dependencySpecifiers) follow(specifier);

    const imports = [...source.matchAll(/\bimport\s*\(\s*(['"])([^'"\n]+)\1\s*\)/g)];
    if (imports.length !== [...source.matchAll(/\bimport\s*\(/g)].length) {
      throw new Error(`ricebox: untracked import in ${path}`);
    }
    for (const specifier of browserWorkerURLs(source, path)) follow(specifier);
    for (const [, , specifier] of imports) {
      // host.ts alone can select Node's Worker API; that branch is not a browser URL.
      if (path === 'sods/runtime/host.js' && specifier === 'node:worker_threads') continue;
      follow(specifier);
    }
  }
  visit(entry);
  return [...files].sort();
}

const core = closure(coreEntry), display = closure(displayEntry).filter(path => !core.includes(path));
writeFileSync(join(out, 'ricebox/distribution/deployment/browser-modules.json'), JSON.stringify({v: 1, core, display}) + '\n', {flag: 'wx'});
