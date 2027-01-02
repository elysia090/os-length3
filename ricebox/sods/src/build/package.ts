import {copyFile,mkdir,mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {execFileSync} from 'node:child_process';
import {dirname,join,resolve} from 'node:path';
import {emitSdk,sdkOutputFiles} from './emit-sdk.ts';

interface PackageManifest {
  exports: Record<string, string | {types: string; default?: string; import?: string}>;
  files: string[];
}
const args=process.argv.slice(2);
if(args.length<3||args.length>4)throw new Error('package requires source, compiler and build directory, plus an optional acknowledged compiler');
const [source,compiler,out,acknowledged]=args.map(value=>resolve(value));
await mkdir(out,{recursive:true});
const stage=await mkdtemp(join(out,'npm-package-'));
try {
  // The source package and the staged package publish one explicit regular
  // inventory. A feature's files are added only to its private staging area.
  const metadata: PackageManifest = JSON.parse(await readFile(join(source,'package.json'),'utf8'));
  const emitted = new Set(sdkOutputFiles(Boolean(acknowledged)));
  const files = metadata.files.filter(name => name !== 'compiler.wasm' && !emitted.has(name));
  await emitSdk(source, stage, Boolean(acknowledged));
  for(const name of files){await mkdir(dirname(join(stage,name)),{recursive:true});await copyFile(join(source,name),join(stage,name));}
  if (acknowledged) {
    // Only the explicitly chosen archive exposes this opt-in feature. It
    // retains the regular compiler and every ordinary package export.
    metadata.exports['./acknowledged-output'] = {
      types:'./src/acknowledged-output.d.mts', default:'./src/acknowledged-output.mjs',
    };
    metadata.exports['./compiler-acknowledged.wasm'] = './compiler-acknowledged.wasm';
    metadata.files.push('src/acknowledged-output.mjs','src/acknowledged-output.d.mts',
      'compiler-acknowledged.wasm','ACKNOWLEDGED-OUTPUT.md');
    await writeFile(join(stage,'package.json'),JSON.stringify(metadata,null,2)+'\n');
    const declarations = 'src/acknowledged-output.d.mts';
    await copyFile(join(source,declarations),join(stage,declarations));
    await copyFile(join(source,'src','build','ACKNOWLEDGED-OUTPUT.md'),join(stage,'ACKNOWLEDGED-OUTPUT.md'));
    await copyFile(acknowledged,join(stage,'compiler-acknowledged.wasm'));
  } else {
    await copyFile(join(source,'package.json'),join(stage,'package.json'));
  }
  await copyFile(compiler,join(stage,'compiler.wasm'));
  const result: {filename: string}[]=JSON.parse(execFileSync('npm',['pack','--offline','--ignore-scripts','--json','--pack-destination',out],{cwd:stage,encoding:'utf8',env:{...process.env,npm_config_cache:join(stage,'.npm-cache')}}));
  if(result.length!==1)throw new Error('expected one package');
  console.log(join(out,result[0].filename));
} finally {await rm(stage,{recursive:true,force:true});}
