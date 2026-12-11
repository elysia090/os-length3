// Prepare a local tarball, never publish or resolve registry packages.
import {execFileSync} from 'node:child_process';
import {copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {requireMappedCompiler} from '../../src/compiler-abi.mjs';

const [binary, output] = process.argv.slice(2);
if (!binary || !output || process.argv.length !== 4)
  throw new Error('usage: node test/installed/pack.mjs COMPILER.wasm OUTPUT-DIR');
const root = fileURLToPath(new URL('../../', import.meta.url));
const pkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
const compiler = new WebAssembly.Module(readFileSync(binary));
requireMappedCompiler(compiler);
const functions = new Set(WebAssembly.Module.exports(compiler).filter(e => e.kind === 'function').map(e => e.name));
if (!['sourceHeader','translate','translateUserspace'].every(n=>functions.has(n)))
  throw new Error('expected the freestanding Sods translator built with this checkout');
const out = resolve(output);
mkdirSync(out, {recursive:true});
const scratch = mkdtempSync(join(out, '.sods-pack-'));
try {
  const stage = join(scratch, 'package');
  mkdirSync(join(stage, 'src'), {recursive:true});
  copyFileSync(join(root,'package.json'), join(stage,'package.json'));
  copyFileSync(join(root,'test/installed/README.md'), join(stage,'README.md'));
  copyFileSync(binary, join(stage,'compiler.wasm'));
  for (const name of ['userspace.mjs','userspace.d.mts']) copyFileSync(join(root,name),join(stage,name));
  // Only ESM runtime code and its type declarations travel. Never include a
  // source tree, native executable, test harness or generated host cache.
  for (const name of readdirSync(join(root,'src'))) if (/\.(?:mjs|d\.mts)$/.test(name))
    copyFileSync(join(root,'src',name), join(stage,'src',name));
  const [record] = JSON.parse(execFileSync('npm',
    ['pack','--offline','--ignore-scripts','--json','--pack-destination',scratch],
    {cwd:stage, encoding:'utf8'}));
  const name = pkg.name+'-'+pkg.version+'.tgz';
  if (record.filename !== name) throw new Error('unexpected packed artifact identity');
  renameSync(join(scratch,name), join(out,name));
  console.log(join(out,name));
} finally {
  rmSync(scratch, {recursive:true,force:true});
}
