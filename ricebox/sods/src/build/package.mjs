import {copyFile,mkdir,mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {execFileSync} from 'node:child_process';
import {dirname,join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const args=process.argv.slice(2),supervisor=args[0]==='--protected-supervisor';
if(supervisor)args.shift();
const [source,compiler,out,profileInput]=args.map(value=>resolve(value));
if(!source||!compiler||!out)throw new Error('package requires source, compiler and build directory');
await mkdir(out,{recursive:true});
const stage=await mkdtemp(join(out,'npm-package-'));
try {
  if(supervisor){
    const adapter=profileInput;
    if(!adapter)throw new TypeError('protected supervisor package requires the machine adapter');
    const {openProtectedSupervisor}=await import(pathToFileURL(adapter));
    if(typeof openProtectedSupervisor!=='function')throw new TypeError('machine adapter does not provide the protected supervisor');
    await openProtectedSupervisor(await readFile(compiler));
    for(const name of ['package.json','README.md','index.mjs','index.d.mts'])
      await copyFile(join(source,'src','machine','supervisor',name),join(stage,name));
    await copyFile(adapter,join(stage,'machine.mjs'));
    await copyFile(compiler,join(stage,'cpu.wasm'));
  }else{
    const acknowledged=profileInput;
    // The source package and the staged package publish one explicit regular
    // inventory. A feature's files are added only to its private staging area.
    const metadata = JSON.parse(await readFile(join(source,'package.json'),'utf8'));
    const files = metadata.files.filter(name => name !== 'compiler.wasm');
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
      for (const file of ['acknowledged-output.mjs','acknowledged-output.d.mts'])
        await copyFile(join(source,'src',file),join(stage,'src',file));
      await copyFile(join(source,'src','build','ACKNOWLEDGED-OUTPUT.md'),join(stage,'ACKNOWLEDGED-OUTPUT.md'));
      await copyFile(acknowledged,join(stage,'compiler-acknowledged.wasm'));
    } else {
      await copyFile(join(source,'package.json'),join(stage,'package.json'));
    }
    await copyFile(compiler,join(stage,'compiler.wasm'));
  }
  const result=JSON.parse(execFileSync('npm',['pack','--offline','--ignore-scripts','--json','--pack-destination',out],{cwd:stage,encoding:'utf8',env:{...process.env,npm_config_cache:join(stage,'.npm-cache')}}));
  if(result.length!==1)throw new Error('expected one package');
  console.log(join(out,result[0].filename));
} finally {await rm(stage,{recursive:true,force:true});}
