// Compare two real Linux process images at the first instruction and after
// self-relocation. External jq is a required original, not generated here.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {withOriginalWorker} from './original-worker.mjs';
import {grantProgram} from './grant-program.mjs';

const [, , jqPath]=process.argv;
if(!jqPath||!process.env.SODS_WASM)throw Error('JQ_ELF and built Sods are required');
const local=n=>fileURLToPath(new URL(n,import.meta.url)),sha=b=>createHash('sha256').update(b).digest('hex');
const compiler=new Uint8Array(readFileSync(process.env.SODS_WASM)), dir=mkdtempSync(join(tmpdir(),'sods-image-'));
const env={IMAGE_ONE:'first:entry',IMAGE_TWO:'second_value'};
const credentials={uid:process.getuid(),gid:process.getgid()};
function exec(file,args,options) {
  const child=spawnSync(file,args,{timeout:15000,...options});assert.ifError(child.error);assert.equal(child.signal,null);
  return child;
}
try {
  function link(path,address) {
    const cc=exec(process.env.CC||'cc',['-nostdlib','-static','-no-pie','-s','-Wl,--build-id=none,-Ttext-segment='+address,'-o',path,local('./process-image.S')]);
    assert.equal(cc.status,0,cc.stderr.toString());
  }
  const fixed=join(dir,'fixed.elf'), tail=join(dir,'pure-bss-past-eof.elf');
  link(fixed,'0x200000');
  // The file position of a pure BSS (p_filesz=0) names no file byte. Move
  // only that header field past EOF and let Linux execute the resulting file.
  // Neither the original jq nor any generated instruction is edited.
  const emptyFileOffset=new Uint8Array(readFileSync(fixed)), h=new DataView(emptyFileOffset.buffer);
  let found=0;
  for(let i=0,ph=Number(h.getBigUint64(32,true));i<h.getUint16(56,true);i++,ph+=56) {
    if(h.getUint32(ph,true)!==1 || h.getBigUint64(ph+32,true)!==0n || h.getBigUint64(ph+40,true)===0n)continue;
    const align=h.getBigUint64(ph+48,true),va=h.getBigUint64(ph+16,true);
    assert(align>=4096n);
    h.setBigUint64(ph+8,((BigInt(emptyFileOffset.length)/align)+2n)*align+va%align,true);++found;
  }
  assert.equal(found,1);writeFileSync(tail,emptyFileOffset,{mode:0o755});
  const fixtures=[
    {name:'fixed',path:fixed,args:['first','second'],stdin:'',stdout:'fixed image and zero BSS\n',status:37},
    {name:'fixed-tail',path:tail,args:['first','second'],stdin:'',stdout:'fixed image and zero BSS\n',status:37},
    {name:'jq',path:resolve(jqPath),args:['.value + 17'],stdin:'{"value":20}\n',stdout:'37\n',status:0},
  ];
  const cc=process.env.CC||'cc', obj=join(dir,'bss.o');
  const assemble=exec(cc,['-c','-o',obj,local('./process-bss.S')]);assert.equal(assemble.status,0,assemble.stderr.toString());
  for(const kind of ['fixed','pie']) {
    const path=join(dir,'readonly-'+kind), script=join(dir,'readonly-'+kind+'.ld'), pie=kind==='pie';
    const cpp=exec(cc,['-E','-P','-x','c',...(pie?['-DPIE']:[]),local('./process-bss.ld.S'),'-o',script]);
    assert.equal(cpp.status,0,cpp.stderr.toString());
    const link=exec(cc,['-nostdlib',...(pie?['-static-pie']:['-static','-no-pie']),'-Wl,--build-id=none,-z,noexecstack,-T,'+script,obj,'-o',path]);
    assert.equal(link.status,0,link.stderr.toString());
    fixtures.push({name:'readonly-'+kind,path,args:[],stdin:'',stdout:'',status:37});
  }
  const inputs={}, cases=[], native={}, refused={};
  for(const f of fixtures) {
    const b=new Uint8Array(readFileSync(f.path)), digest=sha(b);
    if(f.name==='jq')assert.equal(digest,'457848aca4c3278e5bbe83f979c8c735e7fac45b4291bc93c75c0579f24b46cf');
    inputs[f.name]=b;
    const probe=exec('gdb',['-nx','-q','-batch','-x',local('./process-image.gdb'),'--args',f.path,...f.args],{encoding:'utf8'});
    assert.equal(probe.status,0,probe.stderr);
    const line=probe.stdout.split('\n').find(s=>s.startsWith('IMAGE_EXEC '));
    assert.ok(line,probe.stdout+probe.stderr);
    const image=JSON.parse(line.slice('IMAGE_EXEC '.length));
    const child=exec(f.path,f.args,{env,input:f.stdin});
    assert.equal(child.stdout.toString(),f.stdout);assert.equal(child.stderr.length,0);assert.equal(child.status,f.status);
    if(f.name==='jq') {
      assert.equal(image.relative.count,1264);
      assert(image.loads.some(s=>s.tailBytes===7880&&!s.tailNonzero));
    } else if(f.name.startsWith('readonly-')) {
      const partial=image.loads.find(s=>s.file===8&&s.tailBytes===8200);
      const pure=image.loads.find(s=>s.file===0&&s.tailBytes===8192);
      assert.deepEqual(partial.permissions,[[0,4096,'r--'],[4096,4112,'rw-']]);
      assert(partial.tailNonzero>0); // actual ELF metadata in the read-only file page
      assert.deepEqual(pure.permissions,[[0,8192,'rw-']]);assert.equal(pure.tailNonzero,0);
    } else {
      assert.equal(image.entry,0x201000);assert.equal(image.relative.count,0);
      assert(image.loads.some(s=>s.file===0&&s.tailBytes>=90001&&!s.tailNonzero));
    }
    const desc={input:f.name,path:f.path,names:[{path:f.path,digest}],argv:[f.path,...f.args],env:Object.entries(env).map(([k,v])=>k+'='+v),
      stdin:[...Buffer.from(f.stdin)],credentials,staticMain:true,observeImage:true};
    cases.push(desc);
    native[f.name]={image,status:child.status,stdout:[...child.stdout],stderr:[...child.stderr],offsets:[child.stdout.length,0]};
  }
  // A genuine Linux execve rejection, not a shell ENOEXEC fallback or signal.
  const reloc=join(dir,'probe.o');
  const asm=exec(process.env.CC||'cc',['-c','-o',reloc,local('./process-image.S')]);assert.equal(asm.status,0,asm.stderr.toString());
  for(const [name,bytes] of [['not-ELF',Uint8Array.of(17,19,23)],['unlinked-object',new Uint8Array(readFileSync(reloc))]]) {
    const path=join(dir,name);writeFileSync(path,bytes,{mode:0o755});inputs[name]=bytes;
    const child=exec('python3',['-c','import os,sys,resource\nresource.setrlimit(resource.RLIMIT_CORE,(0,0))\ntry: os.execve(sys.argv[1],[sys.argv[1]],{})\nexcept OSError as e: print(e.errno)',path],
      {encoding:'utf8',env:process.env});assert.equal(child.status,0);assert.equal(child.stdout,'8\n');refused[name]=8;
    cases.push({input:name,path,names:[{path,digest:sha(bytes)}],argv:[path],env:[],stdin:[],credentials,staticMain:true});
  }
  // A real image beyond this VM's address limit is valid on Linux, but
  // must fail before staging guest memory, not be rebased into the profile.
  const far=join(dir,'outside-bounded-profile');link(far,'0x18000000');
  const high=exec(far,['first','second'],{env});assert.equal(high.status,37);assert.equal(high.stdout.toString(),'fixed image and zero BSS\n');
  inputs.high=new Uint8Array(readFileSync(far));refused.high=12;
  cases.push({input:'high',path:far,names:[{path:far,digest:sha(inputs.high)}],argv:[far,'first','second'],env:[],stdin:[],credentials,staticMain:true});
  // Policy-only refusal: an executable zero-file region would require an
  // anonymous writable/executable Linux mapping. Do not create it; the
  // bounded TSLinux process refuses the input without running any instruction.
  const execBss=Uint8Array.from(inputs['readonly-fixed']), e=new DataView(execBss.buffer);
  let changed=0;
  for(let j=0,p=Number(e.getBigUint64(32,true));j<e.getUint16(56,true);j++,p+=56)
    if(e.getUint32(p,true)===1&&!e.getBigUint64(p+32,true)&&e.getBigUint64(p+40,true)){
      e.setUint32(p+4,5,true);changed++;
    }
  assert.equal(changed,1);inputs['exec-bss']=execBss;refused['exec-bss']=8;
  cases.push({input:'exec-bss',path:'/policy-only-image',names:[{path:'/policy-only-image',digest:sha(execBss)}],
    argv:['policy-only-image'],env:[],stdin:[],credentials,staticMain:true});
  const node={},worker={};
  for(const desc of cases) {
    const data={...desc,compiler,objects:[{...desc.names[0],bytes:inputs[desc.input]}]};
    if(native[desc.input]){node[desc.input]=await grantProgram(data);assert.deepEqual(node[desc.input],native[desc.input]);}
    else {await assert.rejects(grantProgram(data),e=>e.errno===refused[desc.input]);node[desc.input]={errno:refused[desc.input]};}
  }
  await withOriginalWorker(compiler,inputs,async(execute,version)=>{
    for(const desc of cases) {
      const reply=await execute(desc);
      if(native[desc.input]){assert.ok(!reply.error,reply.error);worker[desc.input]=reply.result;}
      else {assert.equal(reply.errno,refused[desc.input]);worker[desc.input]={errno:reply.errno};}
      assert.deepEqual(worker[desc.input],node[desc.input]);
    }
    console.log(JSON.stringify({compiler:sha(compiler),chromium:version,objects:cases.map(c=>[c.input,c.names[0].digest]),native,node,worker}));
  });
} finally {rmSync(dir,{recursive:true,force:true});}
