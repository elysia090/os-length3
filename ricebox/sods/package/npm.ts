#!/usr/bin/env node
// Local, private package of the three Sods entrances. No artifact fetch,
// install hook, ricebox dependency or new runtime. Node 24 is the build tool.
import {packageTypeScript} from '../../toolchain/package-typescript.ts';
import {writeFileSync, existsSync} from 'node:fs';
import {resolve, join} from 'node:path';
import {fileURLToPath} from 'node:url';
const root = fileURLToPath(new URL('../', import.meta.url));
const out = process.argv[2] && resolve(process.argv[2]);
if (!out) throw new Error('usage: node ricebox/sods/package/npm.ts NEW_DIRECTORY');
if (existsSync(out)) throw new Error(`Refusing to replace an existing directory: ${out}`);
const entries = ['translate', 'host', 'targets'];
packageTypeScript(root, out, entries.map(entry => `runtime/${entry}.ts`), path => {
  if (!path.startsWith('runtime/') || !path.endsWith('.ts')) throw new Error(`Dependency outside sods runtime: ${path}`);
});
writeFileSync(join(out, 'package.json'), JSON.stringify({name:'sods', version:'0.0.0-local', private:true, type:'module',
  engines:{node:'>=24'}, exports:Object.fromEntries(entries.map(name=>[`./${name}`,{types:`./runtime/${name}.ts`,import:`./runtime/${name}.js`}])), files:['runtime','README.md']}, null, 2)+'\n');
writeFileSync(join(out, 'README.md'), `# sods (local package)\n\nThree entrances: sods/translate, sods/host and sods/targets.\nNo ricebox, OCI bundle, package registry, guest root or product is required.\nProvide a trusted translator artifact to loadTranslator. Artifacts are not bundled or downloaded.\nThe caller owns artifact acquisition, integrity, and execution. The kernel-less mode is a separate Ricebox entry.\nPackage checks are not evidence of browser compatibility. The native translator CLI is not an npm export. Target verification labels describe repository evidence, not tests of this package on every target.\n`);
