// Execute the original native/Node/Chromium file-process witnesses. Only the
// filesystem/process owner is source-linked; all CPU JS and compiler bytes
// come from a fresh offline install of the *Rust* archive.
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {copyFile,cp,mkdir,mkdtemp,readFile,rm,symlink} from 'node:fs/promises';
import {createRequire} from 'node:module';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {installArchive, packageManifest} from './support.ts';

// The shared Worker also imports the executable-lifetime witness. Stage the
// dependency, but choose only the original scenario named by the caller.
const file = ['packaged-files.mjs', 'busybox-files.mjs', 'busybox-files-worker.mjs'] as const;
const image=['process-image.mjs','process-image.S','process-image.gdb','process-bss.S','process-bss.ld.S',
  'original-worker.mjs','granted-worker.mjs','grant-program.mjs',
  'dynamic-observation.mjs','process-abi-observation.mjs','process-image-observation.mjs','tls-observation.mjs',
  'lifetime-program.mjs','lifetime-live.mjs','lifetime-counts.mjs'] as const;
const witness=process.argv[3]===undefined?file:process.argv[3]==='static-image'?image:undefined;
if (!witness || !process.argv[2] || !process.env.SODS_PACKAGE_DIR)
  throw Error('Supply the original ELF and the completed Rust package for this witness');
const elf=resolve(process.argv[2]), ricebox=fileURLToPath(new URL('../../../',import.meta.url));
const owner=join(ricebox,'tslinux'), sourceTest=join(owner,'test');
const archiveMeta = await packageManifest();
const archive=resolve(process.env.SODS_PACKAGE_DIR,archiveMeta.name+'-'+archiveMeta.version+'.tgz');
const tools=createRequire(join(sourceTest,witness[0]));
const work=await mkdtemp(join(tmpdir(),'sods-regular-file-package-'));
try {
  await installArchive(archive, work, join(work, 'empty-cache'), {lock: false, timeout: 30_000});
  const installed=createRequire(join(work,'package.json')), compiler=installed.resolve('sods/compiler.wasm');
  // The older, separately scoped mapped image witness still imports the
  // installed SDK by relative path; the file witness uses its package export.
  if (witness===image) await symlink(dirname(compiler),join(work,'sods'),'dir');
  for (const dep of ['esbuild','playwright'])
    await symlink(dirname(tools.resolve(dep+'/package.json')),join(work,'node_modules',dep),'dir');
  await cp(join(ricebox,'host'),join(work,'host'),{recursive:true});
  const dst=join(work,'tslinux'), tests=join(dst,'test');
  await mkdir(tests,{recursive:true});
  await cp(join(owner,'kernel'),join(dst,'kernel'),{recursive:true});
  await copyFile(join(owner,'file-process.ts'),join(dst,'file-process.ts'));
  if (witness===image) await copyFile(join(owner,'mapped-files.ts'),join(dst,'mapped-files.ts'));
  for (const f of witness)
    await copyFile(join(sourceTest,f),join(tests,f));
  const hash=async (file: string)=>createHash('sha256').update(await readFile(file)).digest('hex');
  console.log(JSON.stringify({rustArchive:await hash(archive),installedCompiler:await hash(compiler)}));
  execFileSync(process.execPath,[join(tests,witness[0]),elf,...(witness===file?['--installed']:[])],{
    cwd:work,env:{...process.env,SODS_WASM:compiler},stdio:'inherit',...(witness===file?{timeout:120000}:{}),
  });
} finally { await rm(work,{recursive:true,force:true}); }
