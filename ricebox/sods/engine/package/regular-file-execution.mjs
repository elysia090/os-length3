// Execute the original native/Node/Chromium regular-file witness. Only the
// filesystem/process owner is source-linked; all CPU JS and compiler bytes
// come from a fresh offline install of the *Rust* archive.
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {copyFile,cp,mkdir,mkdtemp,readFile,rm,symlink,writeFile} from 'node:fs/promises';
import {createRequire} from 'node:module';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

if (!process.argv[2] || !process.env.SODS_PACKAGE_DIR)
  throw Error('Set BUSYBOX_ELF and build the Rust package (make check-files-package)');
const elf=resolve(process.argv[2]), ricebox=fileURLToPath(new URL('../../../',import.meta.url));
const owner=join(ricebox,'tslinux'), sourceTest=join(owner,'test');
const archiveMeta=JSON.parse(await readFile(join(ricebox,'sods','package.json'),'utf8'));
const archive=resolve(process.env.SODS_PACKAGE_DIR,archiveMeta.name+'-'+archiveMeta.version+'.tgz');
const tools=createRequire(join(sourceTest,'packaged-files.mjs'));
const work=await mkdtemp(join(tmpdir(),'sods-regular-file-package-'));
try {
  await writeFile(join(work,'package.json'),'{"private":true,"type":"module"}\n');
  execFileSync('npm',['install','--offline','--ignore-scripts','--no-audit','--no-fund','--package-lock=false',archive],
    {cwd:work,env:{...process.env,npm_config_cache:join(work,'empty-cache')},stdio:'pipe',timeout:30000});
  const installed=createRequire(join(work,'package.json')), compiler=installed.resolve('sods/compiler.wasm');
  // TSLinux's existing relative imports resolve to exactly the installed SDK.
  await symlink(dirname(compiler),join(work,'sods'),'dir');
  for (const dep of ['esbuild','playwright'])
    await symlink(dirname(tools.resolve(dep+'/package.json')),join(work,'node_modules',dep),'dir');
  await cp(join(ricebox,'host'),join(work,'host'),{recursive:true});
  const dst=join(work,'tslinux'), tests=join(dst,'test');
  await mkdir(tests,{recursive:true});
  await cp(join(owner,'kernel'),join(dst,'kernel'),{recursive:true});
  await copyFile(join(owner,'file-process.ts'),join(dst,'file-process.ts'));
  for (const f of ['packaged-files.mjs','busybox-files.mjs','busybox-files-worker.mjs'])
    await copyFile(join(sourceTest,f),join(tests,f));
  const hash=async file=>createHash('sha256').update(await readFile(file)).digest('hex');
  console.log(JSON.stringify({rustArchive:await hash(archive),installedCompiler:await hash(compiler)}));
  execFileSync(process.execPath,[join(tests,'packaged-files.mjs'),elf],{
    cwd:work,env:{...process.env,SODS_WASM:compiler},stdio:'inherit',timeout:120000,
  });
} finally { await rm(work,{recursive:true,force:true}); }
