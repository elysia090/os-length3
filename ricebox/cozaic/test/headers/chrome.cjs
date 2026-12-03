'use strict';
const p=require('node:path'), fs=require('node:fs'), http=require('node:http'), cp=require('node:child_process');
const {createHash}=require('node:crypto');
const {chromium}=require(process.env.PLAYWRIGHT||'playwright');
const {COZAIC_WASM, HEADER_NATIVE, OUT_DIR}=process.env;
const includeRootCases=process.env.INCLUDE_ROOT_ARTIFACTS;
if(!COZAIC_WASM||!HEADER_NATIVE||!OUT_DIR)throw Error('set COZAIC_WASM, HEADER_NATIVE and OUT_DIR');
const fixture=p.join(__dirname,'fixture'), out=p.resolve(OUT_DIR);
fs.mkdirSync(out,{recursive:true});
const q={
 '/':['text/html','<!doctype html><title>Shared inline preprocessor proof</title>'],
 '/worker.js':['text/javascript',fs.readFileSync(p.join(__dirname,'worker.js'))],
 '/cozaic.wasm':['application/wasm',fs.readFileSync(COZAIC_WASM)],
};
const h=x=>createHash('sha256').update(x).digest('hex');
const files=fs.readdirSync(fixture, {recursive:true,withFileTypes:true}).filter(x=>x.isFile());
const sources=new Map();
for(const v of files){
 const abs=p.join(v.parentPath||v.path,v.name), rel=p.relative(fixture,abs);
 if(rel!=='Makefile'&&rel!=='driver.c')sources.set(rel,fs.readFileSync(abs,'utf8'));
}
async function main(){
 const server=http.createServer((req,res)=>{
  const route=q[req.url];
  const headers={'Content-Type':route?.[0]||'text/plain'};
  if(includeRootCases)Object.assign(headers,{
   'Cross-Origin-Opener-Policy':'same-origin','Cross-Origin-Embedder-Policy':'require-corp',
  });
  res.writeHead(route?200:404,headers);res.end(route?.[1]||'');
 });
 await new Promise(r=>server.listen(0,'127.0.0.1',r));
 let b;
 try {
  b=await chromium.launch({executablePath:process.env.CHROME,args:['--no-sandbox','--disable-dev-shm-usage']});
  const ctx=await b.newContext({serviceWorkers:'block'}), page=await ctx.newPage(),requests=[];
  ctx.on('request',r=>requests.push(new URL(r.url()).pathname));
  await page.goto('http://127.0.0.1:'+server.address().port);
  await page.evaluate(()=>{
   const w=new Worker('/worker.js',{type:'module'});
   window.call=msg=>new Promise((resolve,reject)=>{
    const t=setTimeout(()=>{w.terminate();reject(Error('timeout'));},20000);
    w.onmessage=({data})=>{
     clearTimeout(t);
     if(msg.holdObject&&data.object)globalThis.heldObject=data.object;
     if(msg.holdText&&typeof data.text==='string')globalThis.heldText=data.text;
     resolve({...data,object:data.object?[...data.object]:undefined});
    };
    w.onerror=e=>{clearTimeout(t);reject(Error(e.message));};
    const enc=new TextEncoder();
    if(msg.files)msg.files=msg.files.map(([k,s])=>[k,typeof s==='string'?enc.encode(s):s]);
    w.postMessage(msg);
   });
  });
  const req=(root,files,locate,options)=>page.evaluate(m=>call(m),{root,files:files&&[...files],locate,...options});
  const ready=await req();
  if(ready.kind!=='ready')throw Error(JSON.stringify(ready));
  const results={}, diagnostics={};
  for(const [suite,dir] of [
   ['phase2',process.env.PHASE2_ORACLE_ARTIFACTS],
   ['sourcePhases',process.env.SOURCE_PHASE_ORACLE_ARTIFACTS],
   ['objectReplacements',process.env.OBJECT_REPLACEMENT_ORACLE_ARTIFACTS]
  ]){
   if(!dir)continue;
   const expected=JSON.parse(fs.readFileSync(p.join(dir,'manifest.json'),'utf8'));
   for(const test of expected.objects){
    const observed=await req('unit.c',test.files,undefined,{holdObject:true,includeRoot:test.includeRoot});
    const bytes=fs.readFileSync(p.join(dir,test.object));
    if(observed.kind!=='object'||!Buffer.from(observed.object).equals(bytes)||
       observed.dependencies.join('|')!==test.dependencies.join('|'))throw Error(suite+' object '+test.name);
   }
   const last=expected.objects.at(-1);
   for(const test of expected.preprocessed){
    const observed=await req('unit.c',test.files,test.offsets,{includeRoot:test.includeRoot});
    if(observed.kind!=='preprocessed'||observed.text!==test.text||
       observed.dependencies.join('|')!==test.dependencies.join('|')||
       JSON.stringify(observed.locations)!==JSON.stringify(test.locations))
     throw Error(suite+' source locations '+test.name+' '+JSON.stringify(observed));
   }
   for(const test of expected.rejects){
    const observed=await req('unit.c',test.files,undefined,{includeRoot:test.includeRoot});
    if(observed.kind!=='reject'||observed.object||
       JSON.stringify(observed.diagnostic)!==JSON.stringify(test.diagnostic))
     throw Error(suite+' diagnostic '+test.name+' '+JSON.stringify(observed));
   }
   const bytes=fs.readFileSync(p.join(dir,last.object));
   const earlier=await page.evaluate(()=>[...globalThis.heldObject]);
   const replay=await req('unit.c',last.files,undefined,{includeRoot:last.includeRoot});
   if(!Buffer.from(earlier).equals(bytes)||replay.kind!=='object'||!Buffer.from(replay.object).equals(bytes))
    throw Error(suite+' retry changed a published object');
   results[suite]={objects:expected.objects.length,preprocessed:expected.preprocessed.length,
    rejects:expected.rejects.length,retained:true};
  }
  for(const [lane,body,expected] of [['before',null,'22 3'],['after','#define SCALE 4u\n','44 3']]) {
   const f=new Map(sources);
   if(body)f.set('local/deep/params.h',body);
   const a=await req('main.c',f),o=await req('other.c',f);
   if(a.kind!=='object'||o.kind!=='object')throw Error(JSON.stringify([a,o]));
   const deps=['main.c','local/defs.h','local/deep/params.h'];
   if(a.dependencies.join('|')!==deps.join('|') || o.dependencies.join('|')!=='other.c')throw Error('bad deps');
   const bytes=Buffer.from(a.object), plain=Buffer.from(o.object);
   if(!bytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,'main-'+lane+'.o')))||
      !plain.equals(fs.readFileSync(p.join(HEADER_NATIVE,'other.o'))))
    throw Error('unmatched native/browser bytes');
   const mainObject=p.join(out,'main-'+lane+'.o'), otherObject=p.join(out,'other.o');
   fs.writeFileSync(mainObject,bytes);fs.writeFileSync(otherObject,plain);
   const linked=p.join(out,'app-'+lane);
   cp.execFileSync(process.env.CC||'cc',[p.join(fixture,'driver.c'),mainObject,otherObject,'-o',linked]);
   const actual=cp.execFileSync(linked,{encoding:'utf8'}).trim();
   if(actual!==expected)throw Error('runtime output: '+actual);
   results[lane]={sha:h(bytes),deps,bytes:bytes.length,actual};
  }
  const removed=await req('undef.c',sources);
  if(removed.kind!=='object'||removed.dependencies.join('|')!=='undef.c|local/undef.h')
   throw Error(JSON.stringify(removed));
  const removedBytes=Buffer.from(removed.object);
  if(!removedBytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,'undef.o'))))
   throw Error('unmatched native/browser #undef object');
  const removedObject=p.join(out,'undef.o'), removedDriver=p.join(out,'undef-driver.c'), verifyRemoved=p.join(out,'verify-undef');
  fs.writeFileSync(removedObject,removedBytes);
  fs.writeFileSync(removedDriver,
   'int before(void), unexpanded(void), after(void);\nint main(void) {return before()!=7 || unexpanded()!=11 || after()!=45;}\n');
  cp.execFileSync(process.env.CC||'cc',[removedDriver,removedObject,'-o',verifyRemoved]);
  cp.execFileSync(verifyRemoved);
  results.undef={sha:h(removedBytes),deps:removed.dependencies,bytes:removedBytes.length,actual:'7 11 45'};
  const guarded=await req('guards.c',sources);
  if(guarded.kind!=='object'||guarded.dependencies.join('|')!=='guards.c|local/guard.h')
   throw Error(JSON.stringify(guarded));
  const guardedBytes=Buffer.from(guarded.object);
  if(!guardedBytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,'guards.o'))))
   throw Error('unmatched native/browser guard object');
  const guardObject=p.join(out,'guards.o'), guardDriver=p.join(out,'guard-driver.c'), verifyGuard=p.join(out,'verify-guard');
  fs.writeFileSync(guardObject,guardedBytes);
  fs.writeFileSync(guardDriver,'int grouped(int);\nint main(void) {return grouped(3)!=11;}\n');
  cp.execFileSync(process.env.CC||'cc',[guardDriver,guardObject,'-o',verifyGuard]);
  cp.execFileSync(verifyGuard);
  results.guards={sha:h(guardedBytes),deps:guarded.dependencies,bytes:guardedBytes.length,actual:11};
  const checkDirectiveTrivia=async(stem,header,directive,bare,bytes)=>{
   const files=new Map(sources), raw=files.get(header);
   const annotated=raw.replace(new RegExp('^#'+directive+'$','gm'),'#'+directive+'/* kept */ /* another */ // rest');
   if(raw===annotated)throw Error('missing bare #'+directive);
   files.set(header,annotated);
   const r=await req(stem,files);
   if(r.kind!=='object'||r.dependencies.join('|')!==bare.dependencies.join('|')||
      !Buffer.from(r.object).equals(bytes))throw Error(JSON.stringify(r));
   return {sha:h(bytes),deps:r.dependencies};
  };
  results.endifTrivia=await checkDirectiveTrivia('guards.c','local/guard.h','endif',guarded,guardedBytes);
  const otherwise=await req('otherwise.c',sources);
  if(otherwise.kind!=='object'||otherwise.dependencies.join('|')!=='otherwise.c|local/otherwise.h')
   throw Error(JSON.stringify(otherwise));
  const altBytes=Buffer.from(otherwise.object);
  if(!altBytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,'otherwise.o'))))
   throw Error('unmatched native/browser alternate-branch object');
  const altObject=p.join(out,'otherwise.o'), altDriver=p.join(out,'alt-driver.c'), verifyAlt=p.join(out,'verify-alt');
  fs.writeFileSync(altObject,altBytes);
  fs.writeFileSync(altDriver,'int otherwise(void);\nint main(void) {return otherwise()!=20;}\n');
  cp.execFileSync(process.env.CC||'cc',[altDriver,altObject,'-o',verifyAlt]);
  cp.execFileSync(verifyAlt);
  results.otherwise={sha:h(altBytes),deps:otherwise.dependencies,bytes:altBytes.length,actual:20};
  results.elseTrivia=await checkDirectiveTrivia('otherwise.c','local/otherwise.h','else',otherwise,altBytes);
  const compat=process.env.COMPAT_ORACLE_ARTIFACTS, compatHeader='local/libc-compat.h';
  const libcRequest=async(profile)=>{
   const file='libc-'+profile+'.c', deps=[file,compatHeader];
   const response=await req(file,deps.map(name=>[name,fs.readFileSync(p.join(compat,name),'utf8')]));
   if(response.kind!=='object'||response.dependencies.join('|')!==deps.join('|'))throw Error(JSON.stringify(response));
   return {bytes:Buffer.from(response.object),deps};
  };
  if(compat){
   results.libcCompat={};
   for(const profile of ['default','libc-first','kernel-first','override']){
    const stem='libc-'+profile, {bytes,deps}=await libcRequest(profile);
    if(!bytes.equals(fs.readFileSync(p.join(compat,stem+'.o'))))throw Error('unmatched libc-compat '+profile);
    const object=p.join(out,stem+'.o'), app=p.join(out,'verify-'+stem);
    fs.writeFileSync(object,bytes);
    cp.execFileSync(process.env.CC||'cc',[p.join(compat,stem+'-driver.c'),object,'-o',app]);
    cp.execFileSync(app);
    results.libcCompat[profile]={sha:h(bytes),bytes:bytes.length,deps};
   }
  }
  const ftp=process.env.FTP_ORACLE_ARTIFACTS, ftpRoot='ftp-record.c', ftpHeader='local/ftp.h';
  const ftpFiles=(edited=false,sourcePrefix='')=>[
   [ftpRoot,sourcePrefix+fs.readFileSync(p.join(ftp,ftpRoot),'utf8')],
   [ftpHeader,fs.readFileSync(p.join(ftp,edited?'ftp-edited.h':ftpHeader),'utf8')],
  ];
  if(ftp){
   results.ftpRecord={};
   for(const [lane,edited] of [['record',false],['edited',true]]){
    const response=await req(ftpRoot,ftpFiles(edited)), deps=[ftpRoot,ftpHeader];
    if(response.kind!=='object'||response.dependencies.join('|')!==deps.join('|'))throw Error(JSON.stringify(response));
    const bytes=Buffer.from(response.object), name='ftp-'+lane+'.o';
    if(!bytes.equals(fs.readFileSync(p.join(ftp,name))))throw Error('unmatched FTP numeric constants '+lane);
    const object=p.join(out,name), app=p.join(out,'verify-ftp-'+lane);
    fs.writeFileSync(object,bytes);
    cp.execFileSync(process.env.CC||'cc',[p.join(ftp,'ftp-record-driver.c'),object,'-o',app]);
    cp.execFileSync(app,edited?['edited']:[]);
    results.ftpRecord[lane]={sha:h(bytes),bytes:bytes.length,deps};
   }
   const optional=await req(ftpRoot,ftpFiles(false,'#define FTP_NAMES 1\n'));
   if(optional.kind!=='reject'||optional.diagnostic.file!==ftpHeader||optional.diagnostic.line!==30||
      optional.diagnostic.column!==1||optional.diagnostic.reason!=='plain char is outside the admitted scalar types')
    throw Error(JSON.stringify(optional));
   results.ftpRecord.optional=optional.diagnostic;
  }
  const cpio=process.env.CPIO_ORACLE_ARTIFACTS;
  if(cpio){
   const modes='cpio-modes.c', spelling='cpio-spelling.c', header='local/cpio.h';
   const read=name=>fs.readFileSync(p.join(cpio,name),'utf8');
   const spellSource=read(spelling), nativeModes=fs.readFileSync(p.join(cpio,'cpio-modes.o'));
   const rawOffset=spellSource.indexOf('    MAGIC,')+4;
   if(rawOffset<4)throw Error('missing original MAGIC use');
   const before=spellSource.slice(0,rawOffset), line=before.split('\n').length,
         column=before.length-before.lastIndexOf('\n');
   results.cpio={};
   for(const lane of ['raw','edited']){
    const head=read(lane==='raw'?header:'cpio-edited.h'), mode=await req(modes,[[modes,read(modes)],[header,head]]);
    if(mode.kind!=='object'||mode.dependencies.join('|')!==[modes,header].join('|')||
       !Buffer.from(mode.object).equals(nativeModes))throw Error('unmatched pinned cpio mode object');
    const expanded=read('cpio-'+lane+'.i'), literal=expanded.indexOf(lane==='raw'?'"070707"':'"070708"');
    if(literal<0)throw Error('missing expected plain string spelling');
    const pp=await req(spelling,[[spelling,spellSource],[header,head]],[literal+2]);
    if(pp.kind!=='preprocessed'||pp.text!==expanded||pp.dependencies.join('|')!==[spelling,header].join('|')||
       pp.locations.length!==1||pp.locations[0].file!==spelling||pp.locations[0].line!==line||
       pp.locations[0].column!==column)throw Error('unmatched cpio spelling or origin '+JSON.stringify(pp));
    const object=p.join(out,'cpio-'+lane+'.o'), intermediate=p.join(out,'cpio-'+lane+'.i'),
          app=p.join(out,'verify-cpio-'+lane);
    fs.writeFileSync(object,Buffer.from(mode.object));fs.writeFileSync(intermediate,pp.text);
    cp.execFileSync(process.env.CC||'cc',[
     p.join(cpio,'cpio-driver.c'),object,'-x','cpp-output',intermediate,'-o',app
    ]);
    cp.execFileSync(app,lane==='raw'?[]:['edited']);
    results.cpio[lane]={object:h(Buffer.from(mode.object)),preprocessed:h(Buffer.from(pp.text)),origin:pp.locations[0]};
   }
  }
  const spliceProof=process.env.SPLICE_ORACLE_ARTIFACTS;
  if(spliceProof){
   const entry='event2-preprocess.c',header='local/keyvalq_struct.h';
   const read=name=>fs.readFileSync(p.join(spliceProof,name),'utf8');
   const pp=read('event2-preprocess.i'), word=pp.indexOf('tqe_next');
   if(word<0)throw Error('missing generated libevent member');
   const observed=await req(entry,[[entry,read(entry)],[header,read(header)]],[word+2]);
   const at=observed.locations?.[0];
   if(observed.kind!=='preprocessed'||observed.text!==pp||observed.dependencies.join('|')!==[entry,header].join('|')||
      at?.file!==header||at?.line!==59||at?.column!==2)throw Error('bad libevent splice source map '+JSON.stringify(observed));
   const crlf=new Map(sources);
   const local='local/macro_continued.h';
   crlf.set(local,sources.get(local).replace(/\n/g,'\r\n'));
   const positive=await req('macro_continued.c',crlf);
   if(positive.kind!=='object'||positive.dependencies.join('|')!=='macro_continued.c|'+local||
      !Buffer.from(positive.object).equals(fs.readFileSync(p.join(HEADER_NATIVE,'macro_continued.o'))))
    throw Error('CRLF macro continuation differs '+JSON.stringify(positive));
   const controls=JSON.parse(read('macro-cut-negatives.json'));
   for(const {source,line,column,reason} of controls){
    const result=await req('bad.c',[['bad.c',source]]);
    const pos=result.diagnostic;
    if(result.kind!=='reject'||result.object||pos.file!=='bad.c'||pos.line!==line||pos.column!==column||
       !pos.reason.includes(reason))throw Error(JSON.stringify(result));
   }
   results.macroSplices={originalTokensSha:h(Buffer.from(pp)),origin:at,
                         crlfObjectSha:h(Buffer.from(positive.object)),rejected:controls.length};
  }
  const elf=process.env.ELF_ORACLE_ARTIFACTS, elfRoot='elf-flags.c', elfHeader='local/elf-em.h';
  const elfFiles=edited=>[
   [elfRoot,fs.readFileSync(p.join(elf,elfRoot),'utf8')],
   [elfHeader,fs.readFileSync(p.join(elf,edited?'elf-em-edited.h':elfHeader),'utf8')],
  ];
  if(elf){
   results.elfFlags={};
   for(const [lane,edited] of [['raw',false],['edited',true]]){
    const r=await req(elfRoot,elfFiles(edited)), deps=[elfRoot,elfHeader];
    if(r.kind!=='object'||r.dependencies.join('|')!==deps.join('|'))throw Error(JSON.stringify(r));
    const bytes=Buffer.from(r.object), name=edited?'elf-flags-edited.o':'elf-flags.o';
    if(!bytes.equals(fs.readFileSync(p.join(elf,name)))||bytes.readUInt16LE(16)!==1||bytes.readUInt16LE(18)!==62)
     throw Error('unmatched x86-64 ELF constants '+lane);
    const object=p.join(out,name), app=p.join(out,'verify-elf-'+lane);
    fs.writeFileSync(object,bytes);
    cp.execFileSync(process.env.CC||'cc',[p.join(elf,'elf-flags-driver.c'),object,'-o',app]);
    cp.execFileSync(app,edited?['edited']:[]);
    results.elfFlags[lane]={sha:h(bytes),bytes:bytes.length,deps};
   }
  }
  const conditionalCases=[
   ['conditions','mode','4 7','int selected(void), already_selected(void);\n'+
    'int main(void) {return selected()!=4 || already_selected()!=7;}\n'],
   ['additive','additive','64 7','int additive_value(void), additive_order(void);\n'+
    'int main(void) {return additive_value()!=64 || additive_order()!=7;}\n'],
   ['multiplicative','multiplicative','303 7','int multiplicative_version(void), multiplicative_division(void);\n'+
    'int main(void) {return multiplicative_version()!=303 || multiplicative_division()!=7;}\n'],
   ['bitwise','bitwise','8 7','int bitwise_alignment(void), bitwise_order(void);\n'+
    'int main(void) {return bitwise_alignment()!=8 || bitwise_order()!=7;}\n'],
   ['comments','comments','1 7','int comment_value(void), comment_spacing(void);\n'+
    'int main(void) {return comment_value()!=1 || comment_spacing()!=7;}\n'],
   ['continued','continued','3 7','int continued_value(void), continued_order(void);\n'+
    'int main(void) {return continued_value()!=3 || continued_order()!=7;}\n'],
   ['selection','selection','4 7','int selection_value(void), selection_order(void);\n'+
    'int main(void) {return selection_value()!=4 || selection_order()!=7;}\n'],
   ['character','character','128 7','int character_value(void), character_order(void);\n'+
    'int main(void) {return character_value()!=128 || character_order()!=7;}\n'],
   ['wide_character','wide_character','32 7','int wide_character_value(void), wide_character_order(void);\n'+
    'int main(void) {return wide_character_value()!=32 || wide_character_order()!=7;}\n'],
   ['alias','alias','41 7 7','int alias_value(void), alias_late_value(void), alias_call(void);\n'+
    'int main(void) {return alias_value()!=41 || alias_late_value()!=7 || alias_call()!=7;}\n'],
   ['function_alias','function_alias','40 1 0 12','int function_alias_valid(int), function_alias_value(void), function_alias_empty(void);\n'+
    'int main(void) {return function_alias_value()!=40 || function_alias_valid(40)!=1 || function_alias_valid(41)!=0 || function_alias_empty()!=12;}\n'],
   ['function_name_alias','function_name_alias','14',
    'static int calls; void seqbuf_dump(void) { calls += 7; }\n'+
    'void alias_name_argument(void), alias_name_body(void);\n'+
    'int main(void) {alias_name_argument(); alias_name_body(); return calls!=14;}\n'],
   ['macro_continued','macro_continued','5 8',
    'int macro_continued(int); unsigned macro_continued_paste(void);\n'+
    'int main(void) {return macro_continued(2)!=5 || macro_continued_paste()!=8u;}\n'],
   ['callable_alias','callable_alias','16 19',
    'int EVP_MD_CTX_get0_md(int x) {return x+2;} int EVP_MD_get_type(int x) {return x*3+1;}\n'+
    'int callable_alias_direct(int), callable_alias_body(int);\n'+
    'int main(void) {return callable_alias_direct(3)!=16 || callable_alias_body(4)!=19;}\n'],
   ['grouped','grouped','2147483647 4294967295 4',
    'int grouped_signed(void), grouped_branch(void); unsigned grouped_unsigned(void);\n'+
    'int main(void) {return grouped_signed()!=2147483647 || grouped_unsigned()!=4294967295u || grouped_branch()!=4;}\n'],
   ['signed_group','signed_group','-1 -2 4 4294967295',
    'int signed_group_err(void), signed_group_bad_argument(void), signed_group_case(void);\n'+
    'unsigned signed_group_unsigned(void);\n'+
    'int main(void) {return signed_group_err()!=-1 || signed_group_bad_argument()!=-2 || signed_group_case()!=4 || signed_group_unsigned()!=4294967295u;}\n'],
   ['minimum_group','minimum_group','-2147483648 -15 4',
    'int minimum_group_value(void), minimum_group_edge(void), minimum_group_case(void);\n'+
    'int main(void) {return minimum_group_value()!=(-2147483647-1) || minimum_group_edge()!=-15 || minimum_group_case()!=4;}\n'],
   ['iso646','iso646','20 1 0 1 7',
    'int iso646_bits(int, int), iso646_truth(int, int), iso646_branch(void);\n'+
    'int main(void) {return iso646_bits(7,2)!=20 || iso646_truth(0,0)!=1 || iso646_truth(0,1)!=0 || iso646_truth(2,3)!=1 || iso646_branch()!=7;}\n'],
   ['fcntl_bits','fcntl_bits','589824 1 1 1 4294967295 1',
    '#define _GNU_SOURCE\n#include <fcntl.h>\n#include <unistd.h>\n'+
    'int fcntl_directory_flags(void), fcntl_getfd_request(void), fcntl_nonblocking(void);\n'+
    'int fcntl_directory_mode(unsigned), fcntl_literal_types(void); unsigned fcntl_uint_max(void);\n'+
    'int main(void) {int flags=fcntl_directory_flags(),fd=open(".",flags); if(fd<0)return 2;\n'+
    'int state=fcntl(fd,fcntl_getfd_request()); if(close(fd)!=0 || state<0)return 3;\n'+
    'return flags!=589824 || !(state&FD_CLOEXEC) || fcntl_nonblocking()!=1 ||\n'+
    'fcntl_directory_mode(0040755)!=1 || fcntl_uint_max()!=4294967295u || fcntl_literal_types()!=1;}\n'],
   ['scalar_types','scalar_types','-3 1431655765 0 18 1 10 -2 9 -7 11 -7 4294967295',
    'typedef struct TypedPair {int lo; unsigned hi;} TypedPair;\n'+
    'struct UnsignedWord {int lo; unsigned hi;};\n'+
    'int typedef_signed(int), typedef_local(int), typedef_loop(int), typedef_mode(unsigned), typedef_extern(unsigned);\n'+
    'unsigned typedef_unsigned(unsigned); TypedPair typedef_pair(int,unsigned); struct UnsignedWord typedef_tag(unsigned);\n'+
    'extern const int typedef_fixed; extern unsigned typedef_mutable;\n'+
    'int typedef_provider(unsigned n){return n==4294967295u ? 9 : 0;}\n'+
    'int main(void){TypedPair p=typedef_pair(-2,9); struct UnsignedWord t=typedef_tag(11);\n'+
    'return typedef_signed(-9)!=-3 || typedef_unsigned(4294967295u)!=1431655765u || typedef_local(-1)!=0 ||\n'+
    'typedef_loop(3)!=18 || typedef_mode(0040755)!=1 || typedef_extern(4294967295u)!=10 ||\n'+
    'p.lo!=-2 || p.hi!=9u || t.lo!=-7 || t.hi!=11u || typedef_fixed!=-7 || typedef_mutable!=4294967295u;}\n'],
   ['cast_words','cast_words','cast checks: 1',fs.readFileSync(p.join(__dirname,'cast_driver.c'),'utf8')],
   ['character_words','character_words','record escape: -1',
    fs.readFileSync(p.join(__dirname,'character_words_driver.c'),'utf8')],
   ['enum_words','enum_words','Ricebox enum values and scopes',
    fs.readFileSync(p.join(__dirname,'enum_words_driver.c'),'utf8')],
   ['lp64_transport','lp64_transport','LP64 scalar values, 6 registers and 7th stack argument',
    fs.readFileSync(p.join(__dirname,'lp64_driver.c'),'utf8')]
  ];
  for(const [stem,header,actual,driver] of conditionalCases){
   const conditioned=await req(stem+'.c',sources), deps=[stem+'.c','local/'+header+'.h'];
   if(conditioned.kind!=='object'||conditioned.dependencies.join('|')!==deps.join('|'))
    throw Error(JSON.stringify(conditioned));
   const condBytes=Buffer.from(conditioned.object), condObject=p.join(out,stem+'.o');
   if(!condBytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,stem+'.o'))))
    throw Error('unmatched native/browser conditional object '+stem);
   const condDriver=p.join(out,stem+'-driver.c'), verifyCond=p.join(out,'verify-'+stem);
   fs.writeFileSync(condObject,condBytes);
   fs.writeFileSync(condDriver,driver);
   cp.execFileSync(process.env.CC||'cc',[condDriver,condObject,'-o',verifyCond]);
   cp.execFileSync(verifyCond);
   results[stem]={sha:h(condBytes),deps,bytes:condBytes.length,actual};
  }
  results.generatedWords=JSON.parse(cp.execFileSync('python3',[p.join(__dirname,'../abi/words.py'),
   '--objects',out],{encoding:'utf8'}));
  const verifyPinnedLP64=(artifacts,object,argv,expected)=>{
   const path=p.join(out,'verify-'+p.basename(object,'.o')+'-pinned');
   cp.execFileSync(process.env.CC||'cc',[p.join(artifacts,'driver.o'),object,'-o',path]);
   const run=cp.spawnSync(path,argv,{encoding:'utf8',timeout:10000});
   if(run.status!==expected)throw Error('pinned LP64 driver: '+JSON.stringify(run));
  };
  const lp64=process.env.LP64_ORACLE_ARTIFACTS;
  if(lp64){
   const stem='lp64_transport', root=stem+'.c', header='local/'+stem+'.h',
    read=name=>fs.readFileSync(p.join(lp64,name));
   const base=p.join(out,stem+'.o');
   if(!fs.readFileSync(base).equals(read(stem+'.o')))throw Error('pinned LP64 object differs');
   verifyPinnedLP64(lp64,base,[],0);
   const extra={};
   for(const [lane,which,argv,expected] of [
    ['lp64-edited',header,['edited'],0],['mutant',root,[],5]
   ]){
    const f=new Map(sources);
    f.set(which,read(lane+(which===header?'.h':'.c')).toString());
    const res=await req(root,f), bytes=Buffer.from(res.object||[]);
    if(res.kind!=='object'||res.dependencies.join('|')!==[root,header].join('|')||
       !bytes.equals(read(lane+'.o')))throw Error('browser LP64 failure in '+lane);
    const object=p.join(out,lane+'.o');
    fs.writeFileSync(object,bytes);
    verifyPinnedLP64(lp64,object,argv,expected);
    extra[lane]={sha:h(bytes),pinnedDriverExit:expected};
   }
   const controls=JSON.parse(read('lp64-negatives.json'));
   for(const {name,header:body,line,column,reason} of controls){
    const r=await req('boundary.c',[['boundary.c','#include "boundary.h"\n'],['boundary.h',body]]);
    const pos=r.diagnostic;
    if(r.kind!=='reject'||r.object||pos.file!=='boundary.h'||pos.line!==line||
       pos.column!==column||!pos.reason.includes(reason))throw Error(name+' '+JSON.stringify(r));
   }
   const repeat=await req(root,sources);
   if(repeat.kind!=='object'||!Buffer.from(repeat.object).equals(read(stem+'.o')))
    throw Error('stale LP64 state after refused inputs');
   results.lp64Pinned={...extra,refusals:controls.length,replayed:true};
  }
  const replayLP64=async(artifacts,stem)=>{
   const root=stem+'.c', header='local/lp64_transport.h',
    read=name=>fs.readFileSync(p.join(artifacts,name));
   const record=JSON.parse(read('native.json')), receipts={};
   for(const [lane,c,headerSource,obj,argv,expected] of [
    ['base',root,'original.h',stem+'.o',[],0],
    ['edited',root,'edited.h','edited.o',['edited'],0],
    ...Object.entries(record.validMutations).map(([variant,exit])=>[
     variant,variant+'.c','original.h',variant+'.o',[],exit])
   ]){
    const result=await req(root,[[root,read(c).toString()],[header,read(headerSource).toString()]]);
    const bytes=Buffer.from(result.object||[]);
    if(result.kind!=='object'||result.dependencies.join('|')!==[root,header].join('|')||
       !bytes.equals(read(obj)))throw Error('browser '+stem+' object differs: '+lane);
    const object=p.join(out,stem+'-'+lane+'.o');
    fs.writeFileSync(object,bytes);
    verifyPinnedLP64(artifacts,object,argv,expected);
    receipts[lane]={sha:h(bytes),pinnedDriverExit:expected};
   }
   for(const [text,reason] of record.refused){
    const bad=await req('unsupported.c',[['unsupported.c',text]]);
    if(bad.kind!=='reject'||bad.object||!bad.diagnostic.reason.includes(reason))
     throw Error(JSON.stringify(bad));
   }
   const retry=await req(root,[[root,read(root).toString()],[header,read('original.h').toString()]]);
   if(retry.kind!=='object'||!Buffer.from(retry.object).equals(read(stem+'.o')))
    throw Error('stale '+stem+' state after refusal');
   return {receipts,record};
  };
  const cmp=process.env.LP64_COMPARE_ORACLE_ARTIFACTS;
  if(cmp){
   const {receipts,record}=await replayLP64(cmp,'lp64_compare');
   results.lp64Compare={...receipts,pairs:record.typePairs,observations:record.valueComparisons};
  }
  const truth=process.env.LP64_TRUTH_ORACLE_ARTIFACTS;
  if(truth){
   const {receipts,record}=await replayLP64(truth,'lp64_truth');
   results.lp64Truth={...receipts,shortCircuitCases:record.shortCircuitCases,
                     wideTests:record.wideTests,dwordTests:record.dwordTests,
                     fusedBodies:record.fusedBodies};
  }
  const bits=process.env.LP64_BITWISE_ORACLE_ARTIFACTS;
  if(bits){
   const {receipts,record}=await replayLP64(bits,'lp64_bitwise');
   results.lp64Bitwise={...receipts,pairs:record.typePairs,observations:record.valueObservations,
                       operationWidths:record.opWidths};
  }
  const addsub=process.env.LP64_ADDSUB_ORACLE_ARTIFACTS;
  if(addsub){
   const {receipts,record}=await replayLP64(addsub,'lp64_addsub');
   results.lp64AddSub={...receipts,pairs:record.typePairs,evaluations:record.definedEvaluations,
                      excludedSignedOverflows:record.signedOverflowsNotExecuted,operationWidths:record.opWidths};
  }
  const shift=process.env.LP64_SHIFT_ORACLE_ARTIFACTS;
  if(shift){
   const {receipts,record}=await replayLP64(shift,'lp64_shift');
   results.lp64Shift={...receipts,pairs:record.typePairs,evaluations:record.definedEvaluations,
                      excludedCounts:record.excludedInvalidCounts,excludedSignedLeft:record.excludedSignedLeft,
                      immediateTails:record.immediateTails,immediateEvaluations:record.immediateEvaluations,
                      operationWidths:record.opWidths};
  }
  const mul=process.env.LP64_MULTIPLY_ORACLE_ARTIFACTS;
  if(mul){
   const {receipts,record}=await replayLP64(mul,'lp64_multiply');
   results.lp64Multiply={...receipts,pairs:record.typePairs,evaluations:record.definedEvaluations,
                         excludedSignedOverflows:record.signedOverflowsNotExecuted,
                         lower8Words:record.lower8Words,operationWidths:record.opWidths};
  }
  const div=process.env.LP64_DIVISION_ORACLE_ARTIFACTS;
  if(div){
   const {receipts,record}=await replayLP64(div,'lp64_division');
   results.lp64Division={...receipts,pairs:record.typePairs,evaluations:record.definedEvaluations,
                         excludedZeroDivisorPairs:record.zeroDivisorPairsNotExecuted,
                         excludedSignedOverflowPairs:record.signedOverflowPairsNotExecuted,
                         ageCases:record.ageCases,turnCases:record.turnCases,operationWidths:record.opWidths};
  }
  const literal=process.env.LP64_LITERAL_ORACLE_ARTIFACTS;
  if(literal){
   const {receipts,record}=await replayLP64(literal,'lp64_literal_suffix');
   results.lp64LiteralSuffix={...receipts,forms:record.literalForms,checks:record.valueAndTypeChecks,
                              alignCases:record.alignCases,dfaCases:record.dfaCases};
  }
  const unary=process.env.LP64_UNARY_ORACLE_ARTIFACTS;
  if(unary){
   const {receipts,record}=await replayLP64(unary,'lp64_unary_sign');
   results.lp64UnarySign={...receipts,plusValues:record.plusValues,minusValues:record.minusValues,
                          excludedSignedMin:record.excludedSignedMin,errnoCases:record.errnoCases};
  }
  const checkEnumHeader=async()=>{
   const artifacts=process.env.ENUM_ORACLE_ARTIFACTS;
   if(!artifacts)return;
   const files=['enum-full.c','local/sunrpc-debug.h','local/snmp.h','local/hw_breakpoint.h','local/vesa.h',
                'local/membarrier.h'];
   const f=files.map(file=>[file,fs.readFileSync(p.join(artifacts,file),'utf8')]);
   const r=await req(files[0],f);
   if(r.kind!=='object'||r.dependencies.join('|')!==files.join('|'))throw Error(JSON.stringify(r));
   const bytes=Buffer.from(r.object);
   if(!bytes.equals(fs.readFileSync(p.join(artifacts,'enum-full.o'))))
    throw Error('unmatched native/browser pinned enum object');
   const object=p.join(out,'enum-full.o'), app=p.join(out,'verify-enum-full');
   fs.writeFileSync(object,bytes);
   cp.execFileSync(process.env.CC||'cc',[p.join(artifacts,'enum-full-driver.c'),object,'-o',app]);
   const actual=cp.execFileSync(app,{encoding:'utf8'}).trim();
   if(actual!=='336 enum constants; ICMP limits 512 512')throw Error(actual);
   const checkWords=async(stem)=>{
    const file=stem+'.c', response=await req(file,[[file,fs.readFileSync(p.join(artifacts,file),'utf8')]]);
    if(response.kind!=='object'||response.dependencies.join('|')!==file)throw Error(JSON.stringify(response));
    const wordBytes=Buffer.from(response.object);
    if(!wordBytes.equals(fs.readFileSync(p.join(artifacts,stem+'.o'))))
     throw Error('unmatched native/browser '+stem+' object');
    const wordObject=p.join(out,stem+'.o'), wordApp=p.join(out,'verify-'+stem);
    fs.writeFileSync(wordObject,wordBytes);
    cp.execFileSync(process.env.CC||'cc',[p.join(artifacts,stem+'-driver.c'),wordObject,'-o',wordApp]);
    cp.execFileSync(wordApp);
    return {sha:h(wordBytes),bytes:wordBytes.length};
   };
   // The new request uses the preceding enum tag as a struct tag.
   const tags=await checkWords('enum-tag');
   const stale=await req('main.c',[['main.c','enum { Fresh=9 };\nint f(void){return CTL_RPCDEBUG;}\n']]);
   if(stale.kind!=='reject'||!stale.diagnostic.reason.includes('unknown variable'))throw Error(JSON.stringify(stale));
   const masks={...await checkWords('enum-or'),typedCases:7};
   const shifts={...await checkWords('enum-shift'),typedCases:11};
   return {sha:h(bytes),bytes:bytes.length,deps:r.dependencies,actual,stale:stale.diagnostic,masks,tags,shifts};
  };
  const checkNumericTail=async()=>{
   const file='numeric-tail.c';
   const text='#define COUNT 0x2au/* starts\n#include "must-not-read.h"\n*/ /* description */ // leftover\n'+
              '#define COUNT 0x2au /* same token */\n#if 0\n#define COUNT 0 /* ignored */ junk\n#endif\n'+
              '#define BOUND 00000000000052U /* fifteen-byte spelling */\n'+
              '#if COUNT == BOUND\nunsigned selected(void){return BOUND;}\n#endif\n';
   const fromMacro=await req(file,[[file,text]]), fromLiteral=await req(file,[[file,'unsigned selected(void){return 42u;}\n']]);
   if(fromMacro.kind!=='object'||fromLiteral.kind!=='object'||fromMacro.dependencies.join('|')!==file||
      !Buffer.from(fromMacro.object).equals(Buffer.from(fromLiteral.object)))
    throw Error(JSON.stringify([fromMacro,fromLiteral]));
   return {sha:h(Buffer.from(fromMacro.object)),deps:fromMacro.dependencies};
  };
  results.numericTail=await checkNumericTail();
  const enumHeader=await checkEnumHeader();
  if(enumHeader)results.enumHeader=enumHeader;
  const macro=await req('macros.c',sources);
  if(macro.kind!=='object'||macro.dependencies.join('|')!=='macros.c|local/range.h')
   throw Error(JSON.stringify(macro));
  const macroBytes=Buffer.from(macro.object);
  if(!macroBytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,'macros.o'))))
   throw Error('unmatched native/browser function macro object');
  const macroObject=p.join(out,'macros.o'), macroDriver=p.join(out,'macro-driver.c'), verifyMacro=p.join(out,'verify-macro');
  fs.writeFileSync(macroObject,macroBytes);
  fs.writeFileSync(macroDriver,
   'int range_width(void), dropped(void);\nint main(void) {return range_width()!=10 || dropped()!=7;}\n');
  cp.execFileSync(process.env.CC||'cc',[macroDriver,macroObject,'-o',verifyMacro]);
  cp.execFileSync(verifyMacro);
  results.macros={sha:h(macroBytes),deps:macro.dependencies,bytes:macroBytes.length,actual:'10 7'};
  const va=await req('variadic.c',sources);
  if(va.kind!=='object'||va.dependencies.join('|')!=='variadic.c|local/variadic.h')
   throw Error(JSON.stringify(va));
  const vaBytes=Buffer.from(va.object), vaObject=p.join(out,'variadic.o');
  if(!vaBytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,'variadic.o'))))
   throw Error('unmatched native/browser variadic function macro object');
  fs.writeFileSync(vaObject,vaBytes);
  const vaDriver=p.join(out,'variadic-driver.c'), verifyVa=p.join(out,'verify-variadic');
  fs.writeFileSync(vaDriver,'unsigned variadic_value(void); int main(void){return variadic_value()!=35u;}\n');
  cp.execFileSync(process.env.CC||'cc',[vaDriver,vaObject,'-o',verifyVa]);
  cp.execFileSync(verifyVa);
  results.variadic={sha:h(vaBytes),deps:va.dependencies,bytes:vaBytes.length,actual:35};
  const pasteCases=[['paste',71],['paste_chain',155]];
  for(const [stem,expected] of pasteCases){
   const pasted=await req(stem+'.c',sources), deps=[stem+'.c','local/'+stem+'.h'];
   if(pasted.kind!=='object'||pasted.dependencies.join('|')!==deps.join('|'))
    throw Error(JSON.stringify(pasted));
   const pasteBytes=Buffer.from(pasted.object), pasteObject=p.join(out,stem+'.o');
   if(!pasteBytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,stem+'.o'))))
    throw Error('unmatched native/browser token paste object '+stem);
   fs.writeFileSync(pasteObject,pasteBytes);
   const pasteDriver=p.join(out,stem+'-driver.c'), verifyPaste=p.join(out,'verify-'+stem), sym=stem+'_value';
   fs.writeFileSync(pasteDriver,`unsigned ${sym}(void); int main(void){return ${sym}()!=${expected}u;}\n`);
   cp.execFileSync(process.env.CC||'cc',[pasteDriver,pasteObject,'-o',verifyPaste]);
   cp.execFileSync(verifyPaste);
   results[stem]={sha:h(pasteBytes),deps,bytes:pasteBytes.length,actual:expected};
  }
  const pp=fs.readFileSync(p.join(HEADER_NATIVE,'stringify.i'),'utf8');
  const label='"alpha += beta"', at=pp.indexOf(label);
  if(at<0)throw Error('missing literal');
  const offsets=[at,at+1,at+label.length-1,pp.indexOf(',',at)];
  const quoteDeps=['stringify.c','local/stringify.h'];
  const sourceLine=sources.get('stringify.c').split('\n')[4];
  const wantLocations=[5,5,5,sourceLine.lastIndexOf(',')+1]
   .map(column=>({file:'stringify.c',line:5,column}));
  const checkQuote=async()=>{
   const quoted=await req('stringify.c',sources,offsets);
   if(quoted.kind!=='preprocessed'||quoted.text!==pp||
      quoted.dependencies.join('|')!==quoteDeps.join('|')||
      JSON.stringify(quoted.locations)!==JSON.stringify(wantLocations))
    throw Error(JSON.stringify(quoted));
   return {sha:h(Buffer.from(pp)),bytes:Buffer.byteLength(pp),deps:quoteDeps,locations:quoted.locations};
  };
  results.stringify=await checkQuote();
  const continued=fs.readFileSync(p.join(HEADER_NATIVE,'continued.i'),'utf8');
  const continuedOffsets=['int continued_value','int continued_order'].map(s=>continued.indexOf(s));
  if(continuedOffsets.some(at=>at<0))throw Error('missing continuation fixture text');
  const checkContinued=async()=>{
   const r=await req('continued.c',sources,continuedOffsets);
   const deps=['continued.c','local/continued.h'];
   const locations=[5,12].map(line=>({file:'continued.c',line,column:1}));
   if(r.kind!=='preprocessed'||r.text!==continued||r.dependencies.join('|')!==deps.join('|')||
      JSON.stringify(r.locations)!==JSON.stringify(locations))throw Error(JSON.stringify(r));
   return {sha:h(Buffer.from(continued)),bytes:Buffer.byteLength(continued),deps,locations};
  };
  results.continuedPreprocessed=await checkContinued();
  const checkAliasSpelling=async(stem,picks,header)=>{
   const file=stem+'.c', text=fs.readFileSync(p.join(HEADER_NATIVE,stem+'.i'),'utf8');
   const deps=header?[file,'local/'+header+'.h']:[file];
   const raw=sources.get(file).split('\n');
   const offsets=picks.map(([s,delta])=>{
    const at=text.indexOf(s);
    if(at<0)throw Error('missing alias spelling '+s);
    return at+delta;
   });
   const locations=picks.map(([,,line,word,delta])=>{
    const at=raw[line-1].indexOf(word);
    if(at<0)throw Error('missing alias origin '+word);
    return {file,line,column:at+1+delta};
   });
   const r=await req(file,sources,offsets);
   if(r.kind!=='preprocessed'||r.text!==text||r.dependencies.join('|')!==deps.join('|')||
      JSON.stringify(r.locations)!==JSON.stringify(locations))throw Error(JSON.stringify(r));
   return {sha:h(Buffer.from(text)),bytes:Buffer.byteLength(text),deps,locations};
  };
  const aliasPicks=[['return 41',7,4,'SELECTED',0],['return alias_late_value()',7,12,'C_FUNCTION',0]];
  const rawAliasPicks=[
   ['"A"',1,5,'RAW_SPELL',0],['A_tail',0,6,'RAW_JOIN',0],
   ["L 'a'",0,8,'ALIAS_PREFIX',0],["L 'a'",2,8,"'",0],["L'a'",1,10,"L'a'",1]
  ];
  const functionAliasPicks=[['<=40',2,2,'cap_valid',0],['return 40',7,3,'CAP_LAST_CAP',0]];
  results.aliasPreprocessed=await checkAliasSpelling('alias',aliasPicks,'alias');
  results.aliasRaw=await checkAliasSpelling('alias_raw',rawAliasPicks);
  results.functionAliasPreprocessed=await checkAliasSpelling('function_alias',functionAliasPicks,'function_alias');
  const nameAliasPicks=[
   ['alias_name_argument(void) { seqbuf_dump()', 'alias_name_argument(void) { '.length,4,'SEQ_DUMPBUF',0],
   ['alias_name_body(void) { seqbuf_dump()', 'alias_name_body(void) { '.length,5,'INVOKE_DUMP',0]
  ];
  results.functionNameAliasPreprocessed=await checkAliasSpelling('function_name_alias',nameAliasPicks,'function_name_alias');
  const callableAliasPicks=[
   ['callable_alias_direct(int key) { return EVP_MD_get_type(', 'callable_alias_direct(int key) { return '.length,6,'EVP_MD_CTX_type',0],
   ['callable_alias_body(int key) { return EVP_MD_get_type(', 'callable_alias_body(int key) { return '.length,7,'CALL_TYPE',0]
  ];
  results.callableAliasPreprocessed=await checkAliasSpelling('callable_alias',callableAliasPicks,'callable_alias');
  const groupedPicks=[
   ['(0x7fffffff)',0,2,'INT_LEAST32_MAX',0],['(0x7fffffff)',11,2,'INT_LEAST32_MAX',0],
   ['(0xffffffffu)',3,3,'UINT_LEAST32_MAX',0],['(0xffffffffu)',12,3,'UINT_LEAST32_MAX',0]
  ];
  results.groupedPreprocessed=await checkAliasSpelling('grouped',groupedPicks,'grouped');
  const signedGroupPicks=[
   ['(-1)',1,2,'NEGATIVE_ALIAS',0],['(-1)',2,2,'NEGATIVE_ALIAS',0],
   ['(-2)',1,3,'E_BAD_ARGUMENT',0],['(-1U)',1,5,'NEGATIVE_UNSIGNED',0]
  ];
  results.signedGroupPreprocessed=await checkAliasSpelling('signed_group',signedGroupPicks,'signed_group');
  const minimumGroupPicks=[
   ['(-1-0x7fffffff)',3,2,'INT_LEAST32_MIN',0],['(-1-0x7fffffff)',4,2,'INT_LEAST32_MIN',0],
   ['(-0xE -1)',5,3,'MINIMUM_EDGE',0],['(-0xE -1)',6,3,'MINIMUM_EDGE',0]
  ];
  results.minimumGroupPreprocessed=await checkAliasSpelling('minimum_group',minimumGroupPicks,'minimum_group');
  const checkMinimumQuotes=async()=>{
   const file='minimum-quotes.c', header='local/minimum_group.h';
   const body='#include "local/minimum_group.h"\n#define RAW(x) #x\n#define SHOW(x) RAW(x)\n'+
              'RAW(MINIMUM_EDGE)\nSHOW(MINIMUM_EDGE)\nSHOW(INTMAX_MIN)\n';
   const q=await req(file,[[file,body],[header,sources.get(header)]],[]);
   const want=['"MINIMUM_EDGE"','"(-0xE - 1 )"','"(-1-0x7fffffffffffffff)"'];
   if(q.kind!=='preprocessed'||q.dependencies.join('|')!==[file,header].join('|')||
      JSON.stringify(q.text.trim().split(/\n+/))!==JSON.stringify(want))throw Error(JSON.stringify(q));
   return {values:want,deps:q.dependencies};
  };
  results.minimumQuotes=await checkMinimumQuotes();
  const iso646Picks=[
   ['value &= bits',6,4,'and_eq',0],['value ^= 3',6,6,'xor_eq',0],[')||(a && b)',1,9,'or',0]
  ];
  results.iso646Preprocessed=await checkAliasSpelling('iso646',iso646Picks,'iso646');
  const checkOperatorSeams=async()=>{
   const file='operator-seams.c',header='local/iso646.h';
   const source='#include "local/iso646.h"\n&bitand&\n&&bitand&&\n||bitor||\nnot=\n'+
                '#define RAW(x) #x\n#define SPELL(x) RAW(x)\nRAW(bitand)\nSPELL(bitand)\n';
   const r=await req(file,[[file,source],[header,sources.get(header)]],[]);
   const want=['& & &','&&& &&','||| ||','! =','"bitand"','"&"'];
   if(r.kind!=='preprocessed'||r.dependencies.join('|')!==[file,header].join('|')||
      JSON.stringify(r.text.trim().split(/\n+/).filter(Boolean))!==JSON.stringify(want))throw Error(JSON.stringify(r));
   return {values:want,deps:r.dependencies};
  };
  results.operatorSeams=await checkOperatorSeams();
  const fcntlPicks=[
   ['0200000 | 02000000',0,2,'O_DIRECTORY',0],['0200000 | 02000000',10,2,'O_CLOEXEC',0],
   ['04000 == 04000',0,4,'O_NDELAY',0]
  ];
  results.fcntlBitsPreprocessed=await checkAliasSpelling('fcntl_bits',fcntlPicks,'fcntl_bits');
  const typedefPicks=[
   ['typedef I32 SignedWord;',8,3,'I32',0],['DecisionWord t=base;',0,16,'DecisionWord',0],
   ['I32 typedef_mode(mode_t',18,24,'mode_t',1]
  ];
  results.scalarTypesPreprocessed=await checkAliasSpelling('scalar_types',typedefPicks,'scalar_types');
  const cut=String.fromCharCode(92)+'\n', cutCRLF=String.fromCharCode(92)+'\r\n';
  const variants={
   ...Object.fromEntries([
    ['numericLimit16','000000000000052U'],
    ['numericAdjoiningName','00000000000052Ux'],
    ['numericAdjoiningDot','00000000000052U.0'],
    ['numericAdjoiningPlus','0xE+1'],
    ['numericAdjoiningMinus','0xE-1'],
    ['numericMissingHexDigits','0x']
   ].map(([key,word])=>[key,[[['main.c','#define N '+word+' /* case */\n']],
     'macro value must be a single integer or identifier token',{file:'main.c',line:1,column:11}]])),
   ...Object.fromEntries([
    ['stringMacroLong','#define S "01234567890123"\n',1,11,'string macro requires one unescaped ASCII literal'],
    ['stringMacroEscape','#define S "a\\n"\n',1,11,'string macro requires one unescaped ASCII literal'],
    ['stringMacroControl','#define S "\t"\n',1,11,'string macro requires one unescaped ASCII literal'],
    ['stringMacroUnclosed','#define S "open\n',1,11,'string macro requires one unescaped ASCII literal'],
    ['stringMacroPrefix','#define S L"x"\n',1,11,'macro value must be a single integer or identifier token'],
    ['stringMacroTokens','#define S "x" "y"\n',1,15,'string macro permits only trivia'],
    ['stringMacroCrossTail','#define S "x"/* across\n*/ 9\n',2,4,'string macro permits only trivia'],
    ['stringMacroConflict','#define S "new"\n#define S "old"\n',2,9,'conflicting macro definition'],
    ['stringMacroCondition','#define S "bad"\n#if S\n#endif\n',2,5,'string literals are not allowed'],
    ['stringMacroElif','#define S "bad"\n#if 0\n#elif S\n#endif\n',3,7,'string literals are not allowed'],
    ['stringAliasDeadCondition','#define S "bad"\n#define A S\n#if 1 || A\n#endif\n',3,10,'string literals are not allowed'],
    ['stringMacroNoCodegen','#define S "code"\nint f(void){return S[0];}\n',2,20,'character outside limited-C token grammar'],
   ].map(([name,source,line,column,message])=>[name,[
    [['main.c','#include "bad.h"\n'],['bad.h',source]],message,{file:'bad.h',line,column}
   ]])),
   system:[[['main.c','#include <stdio.h>\n']],'only quoted'],
   escape:[[['main.c','#include "../nonexistent"\n']],'within the root'],
   argMacro:[[['main.c','#include "bad.h"\n'],['bad.h','#define F(x,...) (x)\nF(7)\n']],
             'C11 variadic macro requires an explicit variable argument',{file:'bad.h',line:2,column:4}],
   vaOpt:[[['main.c','#define F(...) __VA_OPT__(1)\n']],'__VA_OPT__ is unsupported',
           {file:'main.c',line:1,column:16}],
   macroArg:[[['main.c','#include "bad.h"\n'],['bad.h','#define F(x) x\nF(1,2)\n']],
             'too many function macro arguments',{file:'bad.h',line:2,column:6}],
   macroRescan:[[['main.c','#define F(x) x\n#define A() F\nA()(1)\n']],
               'crossing a replacement boundary',{file:'main.c',line:3,column:1}],
   malformedStringify:[[['main.c','#include "bad.h"\n'],['bad.h','#define STR(x) # nope\n']],
                       "macro '#' must precede a parameter",{file:'bad.h',line:1,column:16}],
   stringOutsideC:[[['main.c','#include "bad.h"\n'],['bad.h','#define STR(x) #x\nint f(void){ return STR(alpha); }\n']],
                   'character outside limited-C token grammar',{file:'bad.h',line:2,column:21}],
   invalidPaste:[[['main.c','#include "bad.h"\n'],['bad.h','#define CAT(a,b) a ## b\nCAT(+,/)\n']],
                 'macro token paste must form exactly one',{file:'bad.h',line:2,column:1}],
   longPasteChain:[[['main.c','#include "bad.h"\n'],['bad.h','#define C(a,b,c,d) a ## b ## c ## d\n']],
                   'chain admits at most three operands',{file:'bad.h',line:1,column:32}],
   invalidPastePrefix:[[['main.c','#include "bad.h"\n'],['bad.h','#define C(a,b,c) a ## b ## c\nC(%:,%,:)\n']],
                       'macro token paste must form exactly one',{file:'bad.h',line:2,column:1}],
   invalidPasteEnd:[[['main.c','#include "bad.h"\n'],['bad.h','#define C(a,b,c) a ## b ## c\nC(a,b,+)\n']],
                    'macro token paste must form exactly one',{file:'bad.h',line:2,column:1}],
   cycle:[[['main.c','#include "nested.h"\n'],['nested.h','#include "nested.h"\n']],'include cycle'],
   missing:[[['main.c','#include "not-provided.h"\n']],'missing supplied'],
   diag:[[['main.c','#include "bad.h"\n'],['bad.h','#define Y 4u\nunsigned f(void){return J;}']],
         'unknown variable',{file:'bad.h',line:2}],
   literalDiag:[[['main.c','#include "bad.h"\n'],['bad.h','// comment\r\n   float off;\r\n']],
                'C keyword outside',{file:'bad.h',line:2,column:4}],
   validateBeforeInclude:[[['main.c','#include "not-provided.h"\n \0\n']],
                          'source must be non-NUL ASCII',{file:'main.c',line:2,column:2}],
   malformedUndef:[[['main.c','#include "bad.h"\n'],['bad.h','// preceding line\n#undef VALUE extra\n']],
                   '#undef requires one bounded macro name',{file:'bad.h',line:2,column:8}],
   foreignEndif:[[['main.c','#define YES\n#ifdef YES\n#include "bad.h"\n#endif\n'],['bad.h','#endif\n']],
                 '#endif has no matching conditional',{file:'bad.h',line:1,column:1}],
   foreignElse:[[['main.c','#ifndef NO\n#include "bad.h"\n#endif\n'],['bad.h','#else/**/\n']],
                '#else has no matching conditional',{file:'bad.h',line:1,column:1}],
   inactiveDuplicateElse:[[['main.c','#ifdef OUTER\n#ifdef INNER\n#else/**/\n#else /* twice */\n#endif\n#endif\n']],
                          '#else after #else',{file:'main.c',line:4,column:1}],
   elseTailToken:[[['main.c','#include "bad.h"\n'],['bad.h','#if 0\n#else /* ok */ extra\n#endif\n']],
                  '#else takes no argument',{file:'bad.h',line:2,column:16}],
   elseTailMasked:[[['main.c','#if 0\n#if 0\n#else /* ok */ extra\n#endif\n#endif\n']],
                   '#else takes no argument',{file:'main.c',line:3,column:16}],
   elseTailUnclosed:[[['main.c','#if 0\n#else /*/\n#endif\n']],
                      'unterminated block comment',{file:'main.c',line:2,column:7}],
   elseTailCrossLine:[[['main.c','#if 0\n#else /* across\nlines */ extra\n#endif\n']],
                       '#else takes no argument',{file:'main.c',line:3,column:10}],
   charMacroOverflow:[[['main.c','#include "bad.h"\n'],['bad.h',"#define C '\\x100'\n"]],
                       'character macro requires one supported',{file:'bad.h',line:1,column:11}],
   charMacroTail:[[['main.c',"#define C 'x'/**/5\n"]],
                   'character macro permits only trivia',{file:'main.c',line:1,column:18}],
   charMacroConflict:[[['main.c',"#define C '\\377'\n#define C '\\xff'\n"]],
                       'conflicting macro definition',{file:'main.c',line:2,column:9}],
   charMacroOrigin:[[['main.c','#include "chars.h"\nint f(ALIAS x){return 0;}\n'],
                     ['chars.h',"#define C 'r'\n#define ALIAS C\n"]],
                     'expected int, unsigned int',{file:'main.c',line:2,column:7}],
   badCondition:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1 || (\n#endif\n']],
                'expected conditional operand',{file:'bad.h',line:1,column:11}],
   additiveOverflow:[[['main.c','#include "bad.h"\n'],['bad.h','#if 9223372036854775807L + 1\n#endif\n']],
                     'signed integer overflow',{file:'bad.h',line:1,column:26}],
   deadAdditiveSyntax:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1 || (2 +)\n#endif\n']],
                       'expected conditional operand',{file:'bad.h',line:1,column:14}],
   productOverflow:[[['main.c','#include "bad.h"\n'],['bad.h','#if 9223372036854775807L * 2\n#endif\n']],
                     'signed integer overflow',{file:'bad.h',line:1,column:26}],
   divideByZero:[[['main.c','#include "bad.h"\n'],['bad.h','#if 7 / 0\n#endif\n']],
                   'division by zero',{file:'bad.h',line:1,column:7}],
   signedRemainderOverflow:[[['main.c','#include "bad.h"\n'],['bad.h','#if (-9223372036854775807L - 1) % -1\n#endif\n']],
                               'signed integer overflow',{file:'bad.h',line:1,column:33}],
   deadMultiplySyntax:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1 || (2 *)\n#endif\n']],
                       'expected conditional operand',{file:'bad.h',line:1,column:14}],
   eagerBitAnd:[[['main.c','#include "bad.h"\n'],['bad.h','#if 0 & (1 / 0)\n#endif\n']],
                 'division by zero',{file:'bad.h',line:1,column:12}],
   deadBitwiseSyntax:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1 || (1 &)\n#endif\n']],
                       'expected conditional operand',{file:'bad.h',line:1,column:14}],
   bitwiseAssignment:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1 |= 2\n#endif\n']],
                       'unsupported conditional expression token',{file:'bad.h',line:1,column:7}],
   multilineConditionComment:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1 || /* open\n*/ )\n#endif\n']],
                              'expected conditional operand',{file:'bad.h',line:2,column:4}],
   separatedNumber:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1/**/2\n#endif\n']],
                    'unexpected conditional expression token',{file:'bad.h',line:1,column:10}],
   functionAfterComment:[[['main.c','#include "bad.h"\n'],['bad.h','#define FN(x) x\n#if FN/**/(1)\n#endif\n']],
                         'function macro calls in preprocessing conditions',{file:'bad.h',line:2,column:5}],
   continuedSyntax:[[['main.c','#include "bad.h"\n'],['bad.h','#if (1 + '+cutCRLF+' 2 * '+cutCRLF+'  )\r\n#endif\r\n']],
                    'expected conditional operand',{file:'bad.h',line:3,column:3}],
   joinedInvalidNumber:[[['main.c','#if 0'+cut+'8\n#endif\n']],
                        'invalid conditional integer token',{file:'main.c',line:1,column:5}],
   invalidPhysicalContinuation:[[['main.c','#include "missing.h"\n/*\n#if 1 \0\n && 1\n*/\n']],
                                'source must be non-NUL ASCII',{file:'main.c',line:3,column:7}],
   deadChoiceSyntax:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1 ? 1 : '+cutCRLF+' (2 +)\r\n#endif\r\n']],
                     'expected conditional operand',{file:'bad.h',line:2,column:6}],
   choiceColon:[[['main.c','#include "bad.h"\n'],['bad.h','#if 1 ? 2 3\n#endif\n']],
                "expected ':' in conditional expression",{file:'bad.h',line:1,column:11}],
   liveChoiceDivision:[[['main.c','#include "bad.h"\n'],['bad.h','#if 0 ? 1 : 7 / 0\n#endif\n']],
                       'division by zero',{file:'bad.h',line:1,column:15}],
   deadCharacterEscape:[[['main.c','#include "bad.h"\n'],['bad.h',"#if 1 || "+cutCRLF+" ('\\x100' / 0)\r\n#endif\r\n"]],
                         'character escape exceeds one byte',{file:'bad.h',line:2,column:3}],
   utfCharacter:[[['main.c','#include "bad.h"\n'],['bad.h',"#if u'\\0'-1 > 0\n#endif\n"]],
                 'prefixed character constants',{file:'bad.h',line:1,column:5}],
   wideCharacterEscape:[[['main.c','#include "bad.h"\n'],['bad.h',"#if 1 || "+cutCRLF+" (L'\\x100000000' / 0)\r\n#endif\r\n"]],
                         'wide character escape exceeds 32 bits',{file:'bad.h',line:2,column:3}],
   joinedOverflowingCharacter:[[['main.c',"#if '\\x10"+cut+"0'\n#endif\n"]],
                                'character escape exceeds one byte',{file:'main.c',line:1,column:5}],
   callableAliasBare:[[['main.c','#include "bad.h"\n'],['bad.h','#define F(x) x\n#define A F\nA\n']],
                      'same token cursor',{file:'bad.h',line:3,column:1}],
   callableAliasMultiline:[[['main.c','#define F(x) x\n#define A F\nA\n(7)\n']],
                           'multiline function macro invocation',{file:'main.c',line:3,column:1}],
   callableAliasCrossBody:[[['main.c','#define F(x) x\n#define A F\n#define HEAD() A\nHEAD()(4)\n']],
                           'same token cursor',{file:'main.c',line:4,column:1}],
   callableAliasCrossClose:[[['main.c','#define F(x) x\n#define A F\n#define HEAD(x) A(x\nHEAD(4))\n']],
                            'unterminated function macro invocation',{file:'main.c',line:4,column:1}],
   callableAliasReturnsFunction:[[['main.c','#define G(x) x\n#define F(x) G\n#define A F\nA(1)(2)\n']],
                                 'crossing a replacement boundary',{file:'main.c',line:4,column:1}],
   aliasDeadCondition:[[['main.c','#include "bad.h"\n'],['bad.h','#define F(x) x\n#define A F\n#if 1 || A\n#endif\n']],
                       'object alias to a function macro',{file:'bad.h',line:3,column:10}],
   reservedAliasPrescan:[[['main.c','#define A __LINE__\n#define ID(x) x\nID(A)\n']],
                         'unbound reserved identifier',{file:'main.c',line:3,column:4}],
   cycleAfterPaste:[[['main.c','#define ALIAS LOOP\n#define LOOP LOOP\n#define CAT(a,b) a##b\nCAT(AL,IAS)\n']],
                    'cyclic object alias',{file:'main.c',line:4,column:1}],
   rescanAliasCycle:[[['main.c','#define A B\n#define B A\n#define F() A\nF()\n']],
                     'cyclic object alias',{file:'main.c',line:4,column:1}],
   callableAliasCrossArgument:[[['main.c','#define F(x) x\n#define A F\n#define ID(x) x\nID(A)(2)\n']],
                              'same token cursor',{file:'main.c',line:4,column:4}],
   callableAliasToDisabled:[[['main.c','#define A SELF\n#define SELF(x) A\nSELF(1)(2)\n']],
                            'active function macro',{file:'main.c',line:3,column:1}],
   groupedPlus:[[['main.c','#include "bad.h"\n'],['bad.h','#define G (+1)\n']],
                    'requires one parenthesized integer',{file:'bad.h',line:1,column:11}],
   groupedList:[[['main.c','#define G (1*2)\n']],
                'requires one parenthesized integer',{file:'main.c',line:1,column:11}],
   groupedSuffix:[[['main.c','#define G (1)\n#if G 2\n#endif\n']],
                  'unexpected conditional expression token',{file:'main.c',line:2,column:7}],
   groupedDeadSyntax:[[['main.c','#define G (09)\n#if 0 && G\n#endif\n']],
                      'invalid conditional integer token',{file:'main.c',line:2,column:10}],
   signedGroupDeadSyntax:[[['main.c','#define G (-09)\n#if 0 && G\n#endif\n']],
                           'invalid conditional integer token',{file:'main.c',line:2,column:10}],
   signedGroupTwoSigns:[[['main.c','#define G (- -1)\n']],
                         'requires one parenthesized integer',{file:'main.c',line:1,column:11}],
   signedGroupExtraToken:[[['main.c','#define G (-1-2-3-4)\n']],
                           'requires one parenthesized integer',{file:'main.c',line:1,column:11}],
   differenceNumberJoin:[[['main.c','#define G (-0xE-1)\n']],
                         'requires one parenthesized integer',{file:'main.c',line:1,column:11}],
   differenceDeadSyntax:[[['main.c','#include "bad.h"\n'],['bad.h','#define G (-1-09)\n#if 0 && G\n#endif\n']],
                         'invalid conditional integer token',{file:'bad.h',line:2,column:10}],
   differenceOverflow:[[['main.c','#include "bad.h"\n'],['bad.h','#define G (-9223372036854775807-2)\n#if G\n#endif\n']],
                        'signed integer overflow',{file:'bad.h',line:2,column:5}],
   differenceOutsideC:[[['main.c','#define G (-1-0x7fffffffffffffff)\nint f(void){return G;}\n']],
                        'integer literal outside 32-bit subset',{file:'main.c',line:2,column:20}],
   operatorList:[[['main.c','#define OP & &\n']],
                 'operator macro requires one bounded',{file:'main.c',line:1,column:12}],
   operatorInCondition:[[['main.c','#include "bad.h"\n'],['bad.h','#define OP !=\n#define A OP\n#if A\n#endif\n']],
                        'expected conditional operand',{file:'bad.h',line:3,column:5}],
   assignmentInCondition:[[['main.c','#include "bad.h"\n'],['bad.h','#define OP &=\n#define A OP\n#if 1 || (1 A 2)\n#endif\n']],
                          'unsupported conditional expression token',{file:'bad.h',line:3,column:13}],
   octalDigit:[[['main.c','#include "bad.h"\n'],['bad.h','int f(void){return 078;}\n']],
                'invalid digit in octal integer literal',{file:'bad.h',line:1,column:20}],
   octalMacroDigit:[[['main.c','#include "bad.h"\n'],['bad.h','#define VALUE 09U\nint f(void){return VALUE;}\n']],
                    'invalid digit in octal integer literal',{file:'bad.h',line:2,column:20}],
   octalOverflow:[[['main.c','int f(void){return 040000000000;}\n']],
                   'integer literal outside 32-bit subset',{file:'main.c',line:1,column:20}],
   octalLongSuffix:[[['main.c','int f(void){return 0777ULl;}\n']],
                     'integer literal outside 32-bit subset',{file:'main.c',line:1,column:20}],
   typedefConflict:[[['main.c','#include "bad.h"\n'],['bad.h','typedef int T;\ntypedef unsigned T;\n']],
                     'conflicting typedef types',{file:'bad.h',line:2,column:18}],
   typedefShadow:[[['main.c','typedef int T;\nint f(void){int T=1;return T;}\n']],
                   'cannot be shadowed',{file:'main.c',line:2,column:17}],
   typedefFuture:[[['main.c','#include "bad.h"\n'],['bad.h','int f(void){Later x=1;return x;}\ntypedef int Later;\n']],
                   'unknown variable',{file:'bad.h',line:1,column:13}],
   typedefRequestReset:[[['main.c','int f(void){u32 x=1;return x;}\n']],
                         'unknown variable',{file:'main.c',line:1,column:13}],
   castAssignment:[[['main.c','#include "bad.h"\n'],['bad.h','int f(int x){((int)x)=1;return x;}\n']],
                   'assignment needs a writable lvalue',{file:'bad.h',line:1,column:24}],
   castPreIncrement:[[['main.c','int f(int x){return ++(int)x;}\n']],
                     'increment needs a writable scalar lvalue',{file:'main.c',line:1,column:29}],
   castPostIncrement:[[['main.c','int f(int x){return ((int)x)++;}\n']],
                      'increment needs a writable scalar lvalue',{file:'main.c',line:1,column:29}],
   castCall:[[['main.c','int normal(int x){return x;}\nint f(int x){return (int)normal(x);}\n']],
             'no established 32-bit result',{file:'main.c',line:2,column:21}],
   castAssignmentValue:[[['main.c','int f(int x){return (int)(x=2);}\n']],
                        'no established 32-bit result',{file:'main.c',line:1,column:21}],
   castChoice:[[['main.c','int f(int x){return (int)(x?1:2);}\n']],
               'no established 32-bit result',{file:'main.c',line:1,column:21}],
   castNotCompoundLiteral:[[['main.c','int f(void){return (int){3};}\n']],
                           'scalar compound literals are not supported',{file:'main.c',line:1,column:20}],
   objectCharacterWideByte:[[['main.c','#include "bad.h"\n'],['bad.h',"int f(void){return '\\x100';}\n"]],
                            'character escape exceeds one byte',{file:'bad.h',line:1,column:20}],
   objectCharacterOctalOverflow:[[['main.c',"int f(void){return '\\400';}\n"]],
                                  'character escape exceeds one byte',{file:'main.c',line:1,column:20}],
   objectCharacterHexDigit:[[['main.c',"int f(void){return '\\x';}\n"]],
                            'hexadecimal character escape requires a digit',{file:'main.c',line:1,column:20}],
   objectCharacterMultiple:[[['main.c',"int f(void){return 'ab';}\n"]],
                            'expected one ASCII character',{file:'main.c',line:1,column:20}],
   objectWideStillExcluded:[[['main.c',"int f(void){return L'\\0';}\n"]],
                            'unknown variable',{file:'main.c',line:1,column:20}],
   endifExtraAfterComment:[[['main.c','#include "bad.h"\n'],['bad.h','#if 0\n#endif /* c */ extra\n']],
                           '#endif takes no argument',{file:'bad.h',line:2,column:16}],
   endifUnterminatedComment:[[['main.c','#if 0\n#endif /*/\n']],
                             'unterminated block comment',{file:'main.c',line:2,column:8}],
   endifMultilineTail:[[['main.c','#if 0\n#endif /* c\n*/ extra\n']],
                        '#endif takes no argument',{file:'main.c',line:3,column:4}],
   enumForwardRead:[[['main.c','#include "bad.h"\n'],['bad.h','int f(void){return Later;}\nenum { Later=1 };\n']],
                    'unknown variable',{file:'bad.h',line:1,column:20}],
   enumImplicitOverflow:[[['main.c','enum { High=2147483647, Next };\n']],
                          'implicit enumerator overflows int',{file:'main.c',line:1,column:25}],
   enumDoubleName:[[['main.c','enum { Taken=5 }; enum { Taken=5 };\n']],
                    'enumerator conflicts with an ordinary declaration'],
   enumNotWritable:[[['main.c','enum { A=1 }; int f(void){A=2;return A;}\n']],
                    'assignment needs a writable lvalue'],
   enumShadowedArray:[[['main.c','enum { A=4 }; int f(int A){int n[A];return 0;}\n']],
                      'expected constant array length'],
   numericTailExtra:[[['main.c','#include "bad.h"\n'],['bad.h','#define N 1/**/u\n']],
                     'macro value must be a single integer or identifier token',{file:'bad.h',line:1,column:11}],
   numericTailSpellingConflict:[[['main.c','#define N 1/* old */\n#define N 01/**/\n']],
                                 'conflicting macro definition',{file:'main.c',line:2,column:9}],
   numericTailClosingLineJunk:[[['main.c','#include "bad.h"\n'],
                               ['bad.h','#define N 1/* a\n*/ #include "must-not-read.h"\n']],
                              'macro value must be a single integer',{file:'bad.h',line:2,column:4}],
   numericTailNoClose:[[['main.c','#include "bad.h"\n'],
                         ['bad.h','#define N 1/* a\n#include "must-not-read.h"\n']],
                        'unterminated block comment',{file:'bad.h',line:1,column:12}],
   numericTailNextOrigin:[[['main.c','#include "bad.h"\n'],
                           ['bad.h','#define N 1/* a\r\n*/\r\n   float not_in_this_subset;\r\n']],
                          'C keyword outside the implemented grammar',{file:'bad.h',line:3,column:4}],
   enumOrUnsignedRange:[[['main.c','#include "bad.h"\n'],['bad.h','enum { A=-1 | 0u };\n']],
                         'enumerator value is outside int',{file:'bad.h',line:1,column:10}],
   enumOrMissingOperand:[[['main.c','enum { A=1 | };\n']],
                          'expected one integer or earlier enumerator'],
   enumOrNotLogical:[[['main.c','enum { A=1 || 2 };\n']],
                      'expected } after enum constants'],
   enumShiftCount:[[['main.c','#include "bad.h"\n'],['bad.h','enum { Name=(0 << 32) };\n']],
                    'enumerator shift count is outside 0..31',{file:'bad.h',line:1,column:19}],
   enumShiftNegativeCount:[[['main.c','enum { Name=(1 << -1) };\n']],
                            'enumerator shift count is outside 0..31'],
   enumShiftNegativeLeft:[[['main.c','enum { Name=(-1 << 0) };\n']],
                          'signed enumerator shift is outside int'],
   enumShiftIndependentCountType:[[['main.c','enum { Name=(1 << 31u) };\n']],
                                   'signed enumerator shift is outside int'],
   enumShiftUnsignedRange:[[['main.c','enum { Name=(1u << 31) };\n']],
                            'enumerator value is outside int'],
   enumShiftNotChained:[[['main.c','enum { Name=(1 << 1 << 1) };\n']],
                         'expected ) after enumerator shift'],
   enumShiftNotRight:[[['main.c','enum { Name=(1 >> 1) };\n']],
                       'expected << in parenthesized enumerator shift'],
   enumTagAfterStruct:[[['main.c','#include "bad.h"\n'],['bad.h','struct Clash{int a,b;};\nenum Clash { E=1 };\n']],
                       'enum tag conflicts with an existing tag',{file:'bad.h',line:2,column:6}],
   enumTagBeforeStruct:[[['main.c','enum Clash { E=1 }; struct Clash{int a,b;};\n']],
                        'conflicting or excessive pair types'],
   enumTagNotStructType:[[['main.c','enum Clash { E=1 }; int f(void){struct Clash p={1,2};return p.a;}\n']],
                         'enum tag does not name a pair struct'],
   enumTagNoObjectType:[[['main.c','enum Mode { E=1 }; enum Mode m=E;\n']],
                        'only file-scope enum definitions'],
   maskedElifAfterElse:[[['main.c','#if 0\n#if 0\n#else\n#elif 1\n#endif\n#endif\n']],
                        '#elif after #else',{file:'main.c',line:4,column:1}],
  };
 for(const [k,[f,msg,location]] of Object.entries(variants)){
   const res=await req('main.c',f);
   if(res.kind!=='reject'||!res.diagnostic.reason.includes(msg))throw Error(k+': '+JSON.stringify(res));
   if(location&&Object.entries(location).some(([a,b])=>res.diagnostic[a]!==b))
    throw Error('bad original source map '+JSON.stringify(res));
   diagnostics[k]=res.diagnostic;
  }
  const keywordCases=JSON.parse(fs.readFileSync(p.join(HEADER_NATIVE,'native.json'),'utf8')).keywords;
  const keywordObjects={};
  for(const stem of ['keywords','keyword-identifiers']){
   const root=stem+'.c';
   const files=stem==='keywords'?sources:[[root,fs.readFileSync(p.join(HEADER_NATIVE,root),'utf8')]];
   const candidate=await req(root,files);
   if(candidate.kind!=='object'||candidate.dependencies.join('|')!==root)throw Error(JSON.stringify(candidate));
   const bytes=Buffer.from(candidate.object), name=stem+'.o', object=p.join(out,name);
   if(!bytes.equals(fs.readFileSync(p.join(HEADER_NATIVE,name))))throw Error('unmatched '+stem+' object');
   fs.writeFileSync(object,bytes);
   keywordObjects[stem]=h(bytes);
  }
  const keywordFlow=p.join(out,'keyword-flow');
  cp.execFileSync(process.env.CC||'cc',[p.join(out,'keywords.o'),'-o',keywordFlow]);
  cp.execFileSync(keywordFlow);
  const specialKeywords=[...keywordCases.typeSpecifiers,...(keywordCases.storageSpecifiers||[])];
  for(const word of [...keywordCases.reserved,...specialKeywords]){
   const candidate=await req('bad-keyword.c',[
    ['bad-keyword.c','#include "bad-keyword.h"\n'],
    ['bad-keyword.h','// preceding\r\n  int '+word+'=1;\r\n'],
   ]);
   const at=candidate.diagnostic;
   const why=specialKeywords.includes(word)?'expected declaration name':'C keyword outside the implemented grammar';
   if(candidate.kind!=='reject'||candidate.object||at.file!=='bad-keyword.h'||
      at.line!==2||at.column!==7||at.reason!==why)
    throw Error(word+' '+JSON.stringify(candidate));
  }
  const keywordReplay=await req('keywords.c',sources);
  if(keywordReplay.kind!=='object'||h(Buffer.from(keywordReplay.object))!==keywordObjects.keywords)
   throw Error('stale keyword diagnostic state');
  results.keywords={admitted:keywordCases.admitted,reserved:keywordCases.reserved.length,
                    identifiers:keywordCases.identifiers,objects:keywordObjects};
  const tokens=await req('token_words.c',sources);
  if(tokens.kind!=='object'||tokens.dependencies.join('|')!=='token_words.c')throw Error(JSON.stringify(tokens));
  const tokenObject=Buffer.from(tokens.object), tokenOut=p.join(out,'token_words.o');
  if(!tokenObject.equals(fs.readFileSync(p.join(HEADER_NATIVE,'token_words.o'))))throw Error('unmatched typed token object');
  fs.writeFileSync(tokenOut,tokenObject);
  const tokenWords=p.join(out,'token-words');
  cp.execFileSync(process.env.CC||'cc',[tokenOut,'-o',tokenWords]);
  cp.execFileSync(tokenWords,{timeout:4000});
  const tokenRoot='token-limit.c', tokenHeader='token-limit.h';
  const tokenSource=fs.readFileSync(p.join(HEADER_NATIVE,tokenRoot),'utf8');
  const tokenLine=fs.readFileSync(p.join(HEADER_NATIVE,tokenHeader),'utf8');
  const tokenLimit=extra=>req(tokenRoot,[
   [tokenRoot,tokenSource],
   [tokenHeader,extra?tokenLine.replace(';\r\n    return',';;\r\n    return'):tokenLine],
  ]);
  const limit=await tokenLimit(0);
  if(limit.kind!=='object'||limit.dependencies.join('|')!=='token-limit.c|token-limit.h'||
     !Buffer.from(limit.object).equals(fs.readFileSync(p.join(HEADER_NATIVE,'token-limit.o'))))
   throw Error('unmatched token capacity object');
  const over=await tokenLimit(1), overflow=over.diagnostic;
  if(over.kind!=='reject'||over.object||overflow.file!=='token-limit.h'||overflow.line!==4||
     overflow.column!==1||overflow.reason!=='token capacity exceeded')throw Error(JSON.stringify(over));
  const quotedRoot='quoted-rebind.c';
  const quotedReplay=await req(quotedRoot,[[quotedRoot,
   '#define A S\n#define ID(x) x\n#define S "first"\nID(A)\n#undef S\n'+
   "#define S '\\377'\n#if A < 0\nID(A)\n#endif\n#undef S\n#define S \"last\"\nA\n"
  ]],[]);
  if(quotedReplay.kind!=='preprocessed'||
     JSON.stringify(quotedReplay.text.trim().split(/\n+/))!==JSON.stringify(['"first"',"'\\377'",'"last"']))
   throw Error('stale quoted macro kind '+JSON.stringify(quotedReplay));
  const tokenReplay=await req('token_words.c',sources);
  if(tokenReplay.kind!=='object'||!Buffer.from(tokenReplay.object).equals(tokenObject))
   throw Error('stale typed token state after capacity exhaustion');
  results.tokenRecord={words:h(tokenObject),limit:h(Buffer.from(limit.object)),overflow};
  await checkDirectiveTrivia('guards.c','local/guard.h','endif',guarded,guardedBytes);
  await checkDirectiveTrivia('otherwise.c','local/otherwise.h','else',otherwise,altBytes);
  await checkEnumHeader();
  await checkNumericTail();
  const repeatMacro=await req('macros.c',sources);
  if(repeatMacro.kind!=='object'||h(Buffer.from(repeatMacro.object))!==results.macros.sha)
   throw Error('stale macro state after rejected input');
  const repeatVa=await req('variadic.c',sources);
  if(repeatVa.kind!=='object'||h(Buffer.from(repeatVa.object))!==results.variadic.sha)
   throw Error('stale variadic state after rejected input');
  for(const [stem] of pasteCases){
   const repeatPaste=await req(stem+'.c',sources);
   if(repeatPaste.kind!=='object'||h(Buffer.from(repeatPaste.object))!==results[stem].sha)
    throw Error('stale token paste state after rejected input '+stem);
  }
  await checkQuote();
  await checkContinued();
  await checkAliasSpelling('alias',aliasPicks,'alias');
  await checkAliasSpelling('alias_raw',rawAliasPicks);
  await checkAliasSpelling('function_alias',functionAliasPicks,'function_alias');
  await checkAliasSpelling('function_name_alias',nameAliasPicks,'function_name_alias');
  await checkAliasSpelling('callable_alias',callableAliasPicks,'callable_alias');
  await checkAliasSpelling('grouped',groupedPicks,'grouped');
  await checkAliasSpelling('signed_group',signedGroupPicks,'signed_group');
  await checkAliasSpelling('minimum_group',minimumGroupPicks,'minimum_group');
  await checkMinimumQuotes();
  await checkAliasSpelling('iso646',iso646Picks,'iso646');
  await checkOperatorSeams();
  await checkAliasSpelling('fcntl_bits',fcntlPicks,'fcntl_bits');
  await checkAliasSpelling('scalar_types',typedefPicks,'scalar_types');
  for(const [stem] of conditionalCases){
   const repeatCond=await req(stem+'.c',sources);
   if(repeatCond.kind!=='object'||h(Buffer.from(repeatCond.object))!==results[stem].sha)
    throw Error('stale conditional expression state after rejected input '+stem);
  }
  const repeatAlt=await req('otherwise.c',sources);
  if(repeatAlt.kind!=='object'||h(Buffer.from(repeatAlt.object))!==results.otherwise.sha)
   throw Error('stale conditional state after duplicate error');
  if(compat&&h((await libcRequest('default')).bytes)!==results.libcCompat.default.sha)
   throw Error('stale libc-compat state after negative requests');
  if(ftp){
   const replay=await req(ftpRoot,ftpFiles());
   if(replay.kind!=='object'||h(Buffer.from(replay.object))!==results.ftpRecord.record.sha)
    throw Error('stale character macro state after negative requests');
  }
  if(elf){
   const replay=await req(elfRoot,elfFiles(false));
   if(replay.kind!=='object'||h(Buffer.from(replay.object))!==results.elfFlags.raw.sha)
    throw Error('stale numeric tail state after negative requests');
  }
  if(process.env.ERRNO_ORACLE_ARTIFACTS){
   const artifact=process.env.ERRNO_ORACLE_ARTIFACTS;
   const read=(file,encoding)=>fs.readFileSync(p.join(artifact,file),encoding);
   const checked={};
   for(const [label,header] of [['raw','errno.h'],['edited','edited.h']]){
    const result=await req('errno.c',[['errno.c',read('errno.c','utf8')],['bits/errno.h',read(header,'utf8')]]);
    if(result.kind!=='object'||result.dependencies.join('|')!=='errno.c|bits/errno.h')
     throw Error(JSON.stringify(result));
    const bytes=Buffer.from(result.object);
    if(!bytes.equals(read(label+'.o')))throw Error('unmatched errno object '+label);
    const obj=p.join(out,'errno-'+label+'.o'), exe=p.join(out,'verify-errno-'+label);
    fs.writeFileSync(obj,bytes);
    cp.execFileSync(process.env.CC||'cc',[p.join(artifact,'driver.c'),obj,'-o',exe]);
    if(!cp.execFileSync(exe).equals(read(label+'.out')))throw Error('unmatched errno values '+label);
    checked[label]={sha:h(bytes),bytes:bytes.length,deps:result.dependencies};
   }
   const raw=read('pressure.c','utf8'), expanded=read('pressure.i','utf8');
   const anchor='int after_alias(void){return HIGH_ALIAS;}';
   const locate=expanded.indexOf('return 17;')+'return '.length;
   const pressure=async()=>{
    const x=await req('pressure.c',[['pressure.c',raw]],[locate]);
    const loc=x.locations?.[0];
    if(x.kind!=='preprocessed'||x.dependencies.join('|')!=='pressure.c'||x.text!==expanded||
       loc?.file!=='pressure.c'||loc.line!==raw.split('\n').indexOf(anchor)+1||
       loc.column!==anchor.indexOf('HIGH_ALIAS')+1)
     throw Error('pressure replay or provenance mismatch: '+JSON.stringify(x));
   };
   await pressure();
   const rejected=await req('reject.c',[['reject.c',read('reject.c','utf8')]]);
   const diag=rejected.diagnostic;
   if(rejected.kind!=='reject'||diag?.reason!=='too many object-like macros'||diag.file!=='reject.c'||
      diag.line!==257||diag.column!==9)
    throw Error(JSON.stringify(rejected));
   for(const name of ['fresh','almost','keys']){
    const file=name+'.c', x=await req(file,[[file,read(file,'utf8')]]);
    if(x.kind!=='object'||x.dependencies.join('|')!==file||!Buffer.from(x.object).equals(read(name+'.o')))
     throw Error('stale or unmatched macro table: '+JSON.stringify(x));
   }
   await pressure();
   results.macroNames={...checked,bindings:134,rejectedAt:257,freshAndReplay:true};
  }
  const preprocessingCases=dir=>{
   const cases=JSON.parse(fs.readFileSync(p.join(dir,'manifest.json'),'utf8'));
   const replay=async(x,holdObject=false,holdText=false)=>{
    const read=(k,enc)=>fs.readFileSync(p.join(dir,x.name,k),enc);
    const root=x.root||'unit.c', files=x.inputs.map(k=>[k,read(k,'utf8')]);
    const options={includeRoot:x.includeRoot,holdText}, deps=(x.deps||x.inputs).join('|');
    const r=await req(root,files,x.phase==='object'?undefined:x.locate||[],options);
    if(x.error){
     if(r.kind!=='reject'||r.object!==undefined||r.text!==undefined||
        JSON.stringify(r.diagnostic)!==JSON.stringify(x.error))
      throw Error(x.name+': '+JSON.stringify(r));
    }else{
     if(r.kind!=='preprocessed'||r.text!==read(x.pp,'utf8')||
        r.dependencies.join('|')!==deps||
        JSON.stringify(r.locations)!==JSON.stringify(x.locations||[]))
      throw Error(x.name+' PP/physical locations');
     if(x.object){
      const linked=await req(root,files,undefined,{...options,holdObject});
      if(linked.kind!=='object'||!Buffer.from(linked.object).equals(read(x.object))||
         linked.dependencies.join('|')!==deps)
       throw Error(x.name+' owned object/dependencies');
      r.owned=linked.object;
     }
    }
    return r;
   };
   return {cases,replay};
  };
  const declaredTypes=lp64&&p.join(lp64,'scalar-typedefs');
  if(declaredTypes&&fs.existsSync(p.join(declaredTypes,'manifest.json'))){
   const {cases,replay}=preprocessingCases(declaredTypes), byName=new Map(cases.map(x=>[x.name,x]));
   for(const x of cases)await replay(x);
   const stock=await replay(byName.get('stock'),true);
   const edit=await replay(byName.get('edited'));
   await replay(byName.get('stock-live-narrow'));
   await replay(byName.get('future-typedef'));
   const restored=await replay(byName.get('stock'));
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!Buffer.from(stock.owned).equals(held)||!Buffer.from(restored.owned).equals(held)||
      Buffer.from(edit.owned).equals(held)||stock.text!==restored.text)
    throw Error('scalar typedef reload changed earlier owned output or kept stale typing');
   for(const [label,observed] of [['stock',stock],['edited',edit]]){
    const object=p.join(out,'stdint-'+label+'.o'), exe=p.join(out,'verify-stdint-'+label);
    fs.writeFileSync(object,Buffer.from(observed.owned));
    cp.execFileSync(process.env.CC||'cc',[p.join(declaredTypes,'driver.o'),object,'-o',exe]);
    cp.execFileSync(exe,label==='edited'?['edited']:[]);
   }
   results.scalarTypedefs={fixtures:cases.length,headerDeclarations:28,oldDirectBytes:held.length,
                           sha:h(held),nativeLinked:true,physicalRejections:true,reused:true};
  }
  const hexLiterals=literal&&p.join(literal,'hex-literals');
  if(hexLiterals&&fs.existsSync(p.join(hexLiterals,'manifest.json'))){
   const {cases,replay}=preprocessingCases(hexLiterals), byName=new Map(cases.map(x=>[x.name,x]));
   for(const x of cases)await replay(x);
   const posix=await replay(byName.get('posix'),true);
   const edit=await replay(byName.get('edited'));
   await replay(byName.get('adjacent-name'));
   await replay(byName.get('member-take'));
   const matrix=await replay(byName.get('matrix'));
   const restore=await replay(byName.get('posix'));
   const old=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!old.equals(Buffer.from(posix.owned))||!old.equals(Buffer.from(restore.owned))||
      old.equals(Buffer.from(edit.owned))||restore.text!==posix.text)
    throw Error('full-width literal reuse changed a previous owned result');
   for(const [tag,data,driver,argv] of [
       ['limits-posix',posix,'limits-driver',[]],['limits-edited',edit,'limits-driver',['edited']],
       ['hex-matrix',matrix,'matrix-driver',[]]]){
    const object=p.join(out,tag+'.o'), exe=p.join(out,'verify-'+tag);
    fs.writeFileSync(object,Buffer.from(data.owned));
    cp.execFileSync(process.env.CC||'cc',[p.join(hexLiterals,driver+'.o'),object,'-o',exe]);
    cp.execFileSync(exe,argv);
   }
   results.fullHexLiterals={fixtures:cases.length,headerTokens:46,oldObjectOwned:true,
                            linkedLimitsAndRank:true,finitePhysicalExtent:true,sha:h(old)};
  }
  const localConst=process.env.LOCAL_CONST_ORACLE_ARTIFACTS;
  if(localConst){
   const {cases,replay}=preprocessingCases(localConst), byName=new Map(cases.map(x=>[x.name,x]));
   const ask=name=>replay(byName.get(name));
   for(const c of cases)await replay(c);
   const stock=await replay(byName.get('zeros-header'),true);
   const edited=await ask('zeros-edited');
   await ask('self-init');
   await ask('for-update');
   await ask('live-over');
   await ask('frame-over');
   const restored=await ask('zeros-header');
   const lower=await ask('lower8'),zeros=await ask('zeros'),scope=await ask('scopes');
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(stock.owned))||!held.equals(Buffer.from(restored.owned))||
      !held.equals(Buffer.from(zeros.owned))||held.equals(Buffer.from(edited.owned)))
    throw Error('readonly binding or previously owned object changed across requests');
   for(const [tag,data,driver,argv] of [
       ['lower8',lower,'lower8-driver',[]],['zeros',zeros,'zeros-driver',[]],
       ['zeros-edited',edited,'zeros-driver',['edited']],['scopes',scope,'scope-driver',[]]]){
    const object=p.join(out,'const-'+tag+'.o'),exe=p.join(out,'verify-const-'+tag);
    fs.writeFileSync(object,Buffer.from(data.owned));
    cp.execFileSync(process.env.CC||'cc',[p.join(localConst,driver+'.o'),object,'-o',exe]);
    cp.execFileSync(exe,argv);
   }
   const record=JSON.parse(fs.readFileSync(p.join(localConst,'native.json'),'utf8'));
   results.localConst={...record,workerLinked:true,heldAcrossRejectAndRestore:true};
  }
  const qwordUpdates=process.env.QWORD_UPDATES_ORACLE_ARTIFACTS;
  if(qwordUpdates){
   const {cases,replay}=preprocessingCases(qwordUpdates), byName=new Map(cases.map(x=>[x.name,x]));
   const ask=(name,hold=false)=>replay(byName.get(name),hold);
   const base=await ask('header',true), resultsByName=new Map();
   for(const c of cases)if(c.name!=='header')resultsByName.set(c.name,await replay(c));
   const restored=await ask('header'), read=name=>Buffer.from(resultsByName.get(name).owned);
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(base.owned))||!held.equals(Buffer.from(restored.owned))||
      !held.equals(read('mix'))||held.equals(read('edited'))||base.text!==restored.text)
    throw Error('qword update replay lost a prior object or retained a stale header');
   for(const [name,driver,args] of [
       ['mix','mix-driver',[]],['edited','mix-driver',['edited']],['matrix','matrix-driver',[]],
       ['effects','effect-driver',[]],['dword','dword-driver',[]],['double','double-driver',[]]]){
    const object=p.join(out,'qword-'+name+'.o'), exe=p.join(out,'verify-qword-'+name);
    fs.writeFileSync(object,read(name));
    cp.execFileSync(process.env.CC||'cc',[p.join(qwordUpdates,driver+'.o'),object,'-o',exe]);
    cp.execFileSync(exe,args);
    if(name==='edited'){
     const wrong=cp.spawnSync(exe,[]);
     if(wrong.status!==1)throw Error('valid source edit was not detected by stock mix oracle');
    }
   }
   const relay=p.join(out,'qword-relay.o'), reverse=p.join(out,'verify-qword-reverse');
   fs.writeFileSync(relay,read('relay'));
   cp.execFileSync(process.env.CC||'cc',[p.join(qwordUpdates,'reverse-driver.o'),relay,
      p.join(qwordUpdates,'mix','gcc.o'),'-o',reverse]);
   cp.execFileSync(reverse);
   const {line,...record}=JSON.parse(fs.readFileSync(p.join(qwordUpdates,'native.json'),'utf8'));
   results.qwordUpdates={...record,workerLinked:true,heldAcrossRejectAndRestore:true};
   if(line){
    const first=await ask('line-header',true);
    await ask('line-void');
    await ask('line-non-lvalue-result');
    const editLine=await ask('line-edited');
    await ask('mix');
    const restore=await ask('line-header');
    const owned=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
    if(!owned.equals(Buffer.from(first.owned))||!owned.equals(Buffer.from(restore.owned))||
       !owned.equals(read('line-original'))||owned.equals(Buffer.from(editLine.owned))||first.text!==restore.text)
     throw Error('line-mask replay lost a prior owned object or retained stale source');
    const paths=new Map();
    for(const name of ['line-original','line-bridge','line-edited','other-4']){
     const path=p.join(out,'qword-'+name+'.o');
     fs.writeFileSync(path,read(name));paths.set(name,path);
    }
    const crossed=p.join(out,'verify-and-crossing');
    cp.execFileSync(process.env.CC||'cc',[p.join(qwordUpdates,'and-crossing-driver.o'),paths.get('other-4'),'-o',crossed]);
    cp.execFileSync(crossed);
    const links=JSON.parse(fs.readFileSync(p.join(qwordUpdates,'line-links.json'),'utf8'));
    const expected=fs.readFileSync(p.join(qwordUpdates,'line-expected.stdout'));
    for(const {name,parts,args,status} of links){
     const exe=p.join(out,'verify-line-'+name);
     cp.execFileSync(process.env.CC||'cc',[p.join(qwordUpdates,'line-driver.o'),
        ...parts.map(([c,o])=>o==='unit.o'?paths.get(c):p.join(qwordUpdates,c,o)),'-o',exe]);
     const r=cp.spawnSync(exe,args,{timeout:20000});
     if(r.error||r.status!==status||r.stderr.length||
        !r.stdout.equals(status?Buffer.alloc(0):expected))
      throw Error('linked bounded line-mask differs: '+name);
    }
    const source=Object.fromEntries([
     ['good','line-original','unit.i'],['bad','line-void','bad.h'],['old','mix','unit.i']
    ].map(([k,c,f])=>[k,fs.readFileSync(p.join(qwordUpdates,c,f),'utf8')]));
    const raw=await page.evaluate(async src=>{
     const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
     const e=instance.exports,buffer=e.memory.buffer,mem=new Uint8Array(buffer);
     const inAt=e.compiler_input(),outAt=e.compiler_output(),cap=512*1024;
     const enc=new TextEncoder(),dec=new TextDecoder();
     const call=text=>{const bytes=enc.encode(text);mem.set(bytes,inAt);return e.compiler_run(bytes.length);};
     const hash=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(outAt,outAt+n)))]
                          .map(b=>b.toString(16).padStart(2,'0')).join('');
     const n=call(src.good);
     if(!n||e.compiler_error())throw Error('raw line mask did not compile');
     const sha=await hash(n),all=await hash(cap),lhs='h&=supply()';
     if(call(src.bad)!==0||e.compiler_error_at()!==src.bad.indexOf(lhs)+lhs.length)
      throw Error('raw invalid width lost its first diagnostic');
     const why=e.compiler_error();
     if(!why||dec.decode(mem.subarray(why,mem.indexOf(0,why)))!=='64-bit integer operation outside scalar transport'||
        await hash(cap)!==all)
      throw Error('raw invalid qword-and changed prior bytes or reason');
     const m=call(src.old);
     if(!m||e.compiler_error())throw Error('raw prior xor/multiply no longer compiles');
     const oldSha=await hash(m);
     if(call(src.good)!==n||e.compiler_error()||await hash(n)!==sha||
        e.memory.buffer!==buffer||e.compiler_input()!==inAt||e.compiler_output()!==outAt)
      throw Error('raw qword-and replay lost a view or held product');
     return {sha,oldSha,pages:buffer.byteLength/65536,retained:cap};
    },source);
    if(raw.sha!==line.objectSHA||raw.sha!==h(owned)||raw.oldSha!==h(read('mix'))||raw.pages!==61||
       cases.length!==record.fixtures+line.fixtures||links.length!==line.workerLinks)
     throw Error('line-mask object or coverage changed');
    results.qwordLine={...line,workerLinked:links.length,heldAcrossRejectAndRestore:true,raw};
   }
  }
  const widthCasts=process.env.WIDTH_CASTS_ORACLE_ARTIFACTS;
  if(widthCasts){
   const {cases,replay}=preprocessingCases(widthCasts), byName=new Map(cases.map(x=>[x.name,x]));
   const initial=await replay(byName.get('header'),true), objects=new Map();
   for(const c of cases){
    if(c.name==='header')continue;
    const replayed=await replay(c);
    if(!replayed.owned)continue;
    const path=p.join(out,'width-cast-'+c.name+'.o'), bytes=Buffer.from(replayed.owned);
    fs.writeFileSync(path,bytes);
    objects.set(c.name,{path,bytes});
   }
   const restored=await replay(byName.get('header'));
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(initial.owned))||!held.equals(Buffer.from(restored.owned))||
      !held.equals(objects.get('sum').bytes)||held.equals(objects.get('edited').bytes)||
      initial.text!==restored.text)
    throw Error('width cast replay lost a prior object or retained stale bytes');
   const links=JSON.parse(fs.readFileSync(p.join(widthCasts,'links.json'),'utf8'));
   for(const {case:name,driver,argv,status} of links){
    const exe=p.join(out,'verify-width-cast-'+name);
    cp.execFileSync(process.env.CC||'cc',[p.join(widthCasts,driver+'.o'),objects.get(name).path,'-o',exe]);
    const r=cp.spawnSync(exe,argv);
    if(r.status!==status)throw Error(name+' linked cast witness failed: '+JSON.stringify(r));
   }
   const record=JSON.parse(fs.readFileSync(p.join(widthCasts,'native.json'),'utf8'));
   results.widthCasts={...record,workerLinked:true,heldAcrossRejectAndRestore:true};
  }
  const builtinCtz=process.env.CTZ_ORACLE_ARTIFACTS;
  if(builtinCtz){
   const {cases,replay}=preprocessingCases(builtinCtz), byName=new Map(cases.map(x=>[x.name,x]));
   const initial=await replay(byName.get('header'),true), objects=new Map();
   for(const c of cases){
    if(c.name==='header')continue;
    const r=await replay(c);
    if(!r.owned)continue;
    const path=p.join(out,'ctz-'+c.name+'.o'), bytes=Buffer.from(r.owned);
    fs.writeFileSync(path,bytes);
    objects.set(c.name,{path,bytes});
   }
   const restored=await replay(byName.get('header'));
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(initial.owned))||!held.equals(Buffer.from(restored.owned))||
      !held.equals(objects.get('tree-slot').bytes)||held.equals(objects.get('edited').bytes)||
      initial.text!==restored.text)
    throw Error('ctz replay lost a prior object or retained stale bytes');
   const links=JSON.parse(fs.readFileSync(p.join(builtinCtz,'links.json'),'utf8'));
   for(const {case:name,driver,argv,status} of links){
    const exe=p.join(out,'verify-ctz-'+name);
    cp.execFileSync(process.env.CC||'cc',[p.join(builtinCtz,driver+'.o'),objects.get(name).path,'-o',exe]);
    const r=cp.spawnSync(exe,argv,{timeout:10000});
    if(r.status!==status)throw Error(name+' linked ctz witness failed: '+JSON.stringify(r));
   }
   const record=JSON.parse(fs.readFileSync(p.join(builtinCtz,'native.json'),'utf8'));
   results.builtinCtz={...record,workerLinked:true,heldAcrossRejectAndRestore:true};
  }
  const staticInline=process.env.STATIC_INLINE_ORACLE_ARTIFACTS;
  if(staticInline){
   const {cases,replay}=preprocessingCases(staticInline), byName=new Map(cases.map(x=>[x.name,x]));
   const runCase=name=>replay(byName.get(name));
   for(const c of cases)if(c.name!=='dense-direct')await replay(c);
   const stock=await replay(byName.get('stock'),true);
   const edit=await runCase('edited');
   await runCase('earlier-use');
   await runCase('late-body');
   await runCase('never-declared');
   const publicUse=await runCase('public-reuse');
   const restored=await runCase('stock');
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(stock.owned))||!held.equals(Buffer.from(restored.owned))||
      held.equals(Buffer.from(edit.owned))||held.equals(Buffer.from(publicUse.owned)))
    throw Error('static inline binding stayed stale or a previously owned object changed');
   const second=await runCase('second-tu'),mixed=await runCase('mixed'),dense=await runCase('dense-direct');
   const object=(name,result)=>{
    const file=p.join(out,'local-'+name+'.o');fs.writeFileSync(file,Buffer.from(result.owned));return file;
   };
   const a=object('stock',restored),b=object('second',second),m=object('mixed',mixed),e=object('edited',edit);
   const denseObject=object('dense',dense);
   for(const [driver,objects,args] of [
       ['rot-driver',[a,b],[]],['rot-driver',[b,a],[]],['rot-driver',[e,b],['edited']],
       ['rot-override-driver',[a,b,p.join(staticInline,'override.o')],[]],['mixed-driver',[m],[]],
       ['dense-driver',[denseObject],[]]]){
    const exe=p.join(out,'verify-static-inline');
    cp.execFileSync(process.env.CC||'cc',[p.join(staticInline,driver+'.o'),...objects,'-o',exe]);
    cp.execFileSync(exe,args);
   }
   // The Worker path above tests published ownership. The same module
   // exports also let us compare every byte of the borrowed raw window.
   const rawNames=['valid','early','old-cap','local-cap','reset'];
   const src=Object.fromEntries(rawNames.map(n=>[n,fs.readFileSync(p.join(staticInline,'raw-'+n+'.c'),'utf8')]));
   const raw=await page.evaluate(async src=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const x=instance.exports, mem=new Uint8Array(x.memory.buffer), enc=new TextEncoder(),dec=new TextDecoder();
    const addr=x.compiler_output(), input=x.compiler_input(), size=512*1024;
    const hash=async(n)=>{
     const d=await crypto.subtle.digest('SHA-256',mem.slice(addr,addr+n));
     return [...new Uint8Array(d)].map(b=>b.toString(16).padStart(2,'0')).join('');
    };
    const call=src=>{
     const bytes=enc.encode(src);mem.set(bytes,input);
     const n=x.compiler_run(bytes.length);
     if(x.compiler_output()!==addr||x.compiler_input()!==input||x.memory.buffer!==mem.buffer)
      throw Error('raw compiler memory changed');
     const s=x.compiler_error();
     return {n,reason:s?dec.decode(mem.subarray(s,mem.indexOf(0,s))):null,at:x.compiler_error_at()};
    };
    const good=call(src.valid);
    if(!good.n||good.reason)throw Error('valid static inline raw request failed');
    const goodBytes=await hash(good.n), held=await hash(size);
    const early=call(src.early);
    if(early.n||early.reason!=='unsupported or missing expression'||early.at!==src.early.indexOf('+;')+1||
       await hash(size)!==held)throw Error('early error touched prior raw object');
    const reset=call(src.reset);
    if(!reset.n||reset.reason)throw Error('raw public reuse failed');
    const publicBytes=await hash(reset.n);
    const prefixes=[];
    for(const key of ['old-cap','local-cap']){
     const err=call(src[key]);
     if(err.n||err.reason!=='module exceeds output capacity'||err.at)throw Error('raw cap: '+key);
     prefixes.push(await hash(size));
    }
    const restored=call(src.valid);
    if(restored.n!==good.n||restored.reason||await hash(restored.n)!==goodBytes)
      throw Error('raw recovery failed');
    return {good:goodBytes,publicObject:publicBytes,prefixes};
   },src);
   const native=JSON.parse(fs.readFileSync(p.join(staticInline,'native.json'),'utf8'));
   if(raw.good!==h(held)||raw.publicObject!==h(Buffer.from(publicUse.owned))||
      raw.prefixes.join()!==[native.rawOldPrefix,native.rawLocalPrefix].join())
    throw Error('unmatched complete raw prefix or ordinary reset on browser');
   results.staticInline={...native,workerLinked:true,rawBrowser:true};
  }
  const staticDefinitions=process.env.STATIC_DEFINITIONS_ORACLE_ARTIFACTS;
  if(staticDefinitions){
   const {cases,replay}=preprocessingCases(staticDefinitions), byName=new Map(cases.map(x=>[x.name,x]));
   const initial=await replay(byName.get('header'),true), objects=new Map();
   for(const c of cases){
    if(c.name==='header')continue;
    const r=await replay(c);
    if(!r.owned)continue;
    const path=p.join(out,'static-def-'+c.name+'.o'), bytes=Buffer.from(r.owned);
    fs.writeFileSync(path,bytes);
    objects.set(c.name,{path,bytes});
   }
   const restored=await replay(byName.get('header'));
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(initial.owned))||!held.equals(Buffer.from(restored.owned))||
      !held.equals(objects.get('small').bytes)||held.equals(objects.get('edited').bytes)||
      initial.text!==restored.text)
    throw Error('static definition replay lost a prior object or retained stale bytes');
   const links=JSON.parse(fs.readFileSync(p.join(staticDefinitions,'links.json'),'utf8'));
   for(const {cases:names,driver,stdout} of links){
    const exe=p.join(out,'verify-static-def-'+names.join('-'));
    cp.execFileSync(process.env.CC||'cc',[p.join(staticDefinitions,driver+'.o'),
       ...names.map(name=>objects.get(name).path),'-o',exe]);
    const r=cp.execFileSync(exe,{timeout:10000,maxBuffer:1024*1024});
    if(stdout&&!r.equals(fs.readFileSync(p.join(staticDefinitions,stdout))))
     throw Error('linked static scalar values differ: '+names.join(','));
   }
   const record=JSON.parse(fs.readFileSync(p.join(staticDefinitions,'native.json'),'utf8'));
   results.staticDefinitions={...record,workerLinked:true,heldAcrossRejectAndRestore:true};
  }
  const staticData=process.env.STATIC_DATA_ORACLE_ARTIFACTS;
  if(staticData){
   const {cases,replay}=preprocessingCases(staticData),byName=new Map(cases.map(c=>[c.name,c])),objects=new Map();
   const original=await replay(byName.get('quoted'),true);
   for(const c of cases){
    const r=await replay(c);
    if(!r.owned)continue;
    const obj=p.join(out,'static-data-'+c.name+'.o');
    fs.writeFileSync(obj,Buffer.from(r.owned));
    objects.set(c.name,obj);
   }
   const restored=await replay(byName.get('quoted'));
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(original.owned))||!held.equals(Buffer.from(restored.owned))||
      held.equals(fs.readFileSync(objects.get('edited')))||original.text!==restored.text)
    throw Error('static data edit or reject left stale object ownership');
   const raw=JSON.parse(fs.readFileSync(p.join(staticData,'raw.json'),'utf8'));
   const late=fs.readFileSync(p.join(staticData,'serialize-over.c'),'utf8');
   const checks=await page.evaluate(async({valid,rows,late})=>{
    const e=(await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'))).instance.exports;
    const view=e.memory.buffer,mem=new Uint8Array(view),enc=new TextEncoder(),dec=new TextDecoder();
    const input=e.compiler_input(),output=e.compiler_output(),capacity=512*1024;
    const compile=s=>{const b=enc.encode(s);mem.set(b,input);return e.compiler_run(b.length);};
    const n=compile(valid),owned=mem.slice(output,output+capacity);
    if(!n||e.compiler_error())throw Error('initial static data raw object');
    for(const row of rows){
     if(compile(row.source)||!e.compiler_error()||e.compiler_error_at()!==row.offset||
        !owned.every((v,i)=>v===mem[output+i]))throw Error('raw static data refusal/ownership '+row.name);
     const p=e.compiler_error(),reason=dec.decode(mem.subarray(p,mem.indexOf(0,p)));
     if(reason!==row.why)throw Error(row.name+' diagnostic '+reason);
    }
    if(compile(valid)!==n||e.compiler_error()||view!==e.memory.buffer||
       input!==e.compiler_input()||output!==e.compiler_output()||
       !owned.every((v,i)=>v===mem[output+i]))throw Error('raw reused static data state');
    if(compile(late)||!e.compiler_error()||e.compiler_error_at())
     throw Error('static data late serialization must fail without object');
    const diag=e.compiler_error(),reason=dec.decode(mem.subarray(diag,mem.indexOf(0,diag)));
    if(reason!=='module exceeds output capacity')throw Error(reason);
    const bytes=new Uint8Array(await crypto.subtle.digest('SHA-256',mem.subarray(output,output+capacity)));
    const prefix=[...bytes].map(v=>v.toString(16).padStart(2,'0')).join('');
    if(compile(valid)!==n||e.compiler_error()||view!==e.memory.buffer||
       !owned.subarray(0,n).every((v,i)=>v===mem[output+i]))
     throw Error('static data raw object not restored after late failure');
    return {rows:rows.length,pages:view.byteLength/65536,bytes:capacity,prefix};
   },{valid:fs.readFileSync(p.join(staticData,'quoted','unit.i'),'utf8'),rows:raw,late});
   if(checks.prefix!==h(fs.readFileSync(p.join(staticData,'serialize-prefix.bin'))))
    throw Error('static data serializer prefix differs from independent native model');
   const links=JSON.parse(fs.readFileSync(p.join(staticData,'links.json'),'utf8'));
   for(const {names,parts,driver,pie,status=0,args=[]} of links){
    const exe=p.join(out,'static-data-linked');
    cp.execFileSync(process.env.CC||'cc',['-'+pie,p.join(staticData,'driver'+driver+'.o'),
       ...names.map((n,i)=>!parts||parts[i]==='unit.o'?objects.get(n):p.join(staticData,n,parts[i])),
       '-o',exe]);
    const r=cp.spawnSync(exe,args,{timeout:10000});
    const want=status?Buffer.alloc(0):fs.readFileSync(p.join(staticData,'expected.stdout'));
    if(r.status!==status||!r.stdout.equals(want)||r.stderr.length)
     throw Error('linked static data: '+names.join(',')+' '+r.status);
   }
   results.staticData={...JSON.parse(fs.readFileSync(p.join(staticData,'native.json'),'utf8')),
                       workerLinks:links.length,rawReuse:checks};
  }
  const replayBorrowedPointer=async(dir,tag,verifyELF=false)=>{
   const read=(name,enc)=>fs.readFileSync(p.join(dir,name),enc);
   const {cases,replay}=preprocessingCases(dir),byName=new Map(cases.map(c=>[c.name,c]));
   const base=await replay(byName.get('word-route'),true), objects=new Map();
   for(const c of cases){
    const r=await replay(c);
    if(!r.owned)continue;
    const obj=p.join(out,tag+'-'+c.name+'.o');
    fs.writeFileSync(obj,Buffer.from(r.owned));
    objects.set(c.name,obj);
   }
   const restored=await replay(byName.get('word-route'));
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(base.owned))||!held.equals(Buffer.from(restored.owned))||
      held.equals(fs.readFileSync(objects.get('edited')))||base.text!==restored.text)
    throw Error('typed pointer edit or reject changed an earlier owned object');
   const raw=await page.evaluate(async ({text,checks})=>{
    const {instance,module}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,view=e.memory.buffer,mem=new Uint8Array(view),enc=new TextEncoder(),dec=new TextDecoder();
    const input=e.compiler_input(),output=e.compiler_output(),capacity=512*1024;
    const compile=s=>{const b=enc.encode(s);mem.set(b,input);return e.compiler_run(b.length);};
    const n=compile(text),owned=mem.slice(output,output+capacity);
    if(!n||e.compiler_error())throw Error('typed pointer raw initial object');
    const verifyView=()=>{
     if(e.memory.buffer!==view||e.compiler_output()!==output||e.compiler_input()!==input||
        !owned.every((v,i)=>v===mem[output+i]))throw Error('raw typed pointer changed held output or view');
    };
    for(const row of checks){
     if(compile(row.source)||!e.compiler_error()||e.compiler_error_at()!==row.offset)
      throw Error('typed pointer raw offset: '+row.name);
     const at=e.compiler_error(),why=dec.decode(mem.subarray(at,mem.indexOf(0,at)));
     if(why!==row.why)throw Error('typed pointer raw diagnostic: '+row.name+' '+why);
     verifyView();
    }
    if(compile(text)!==n||e.compiler_error())throw Error('typed pointer raw restore');
    verifyView();
    const hash=new Uint8Array(await crypto.subtle.digest('SHA-256',owned.subarray(0,n)));
    return {checks:checks.length,pages:view.byteLength/65536,ownedBytes:owned.length,
     imports:WebAssembly.Module.imports(module).length,exports:WebAssembly.Module.exports(module).length,
     sha:[...hash].map(b=>b.toString(16).padStart(2,'0')).join('')};
   },{text:base.text,checks:JSON.parse(read('raw.json','utf8'))});
   if(raw.pages!==61||raw.imports!==0||raw.exports!==22||raw.ownedBytes!==524288||raw.sha!==h(held))
    throw Error('typed pointer raw memory or import/export contract');
   const oracle=read('reference-root.txt','utf8').trim();
   const gcc=p.join(oracle,'usr/bin/gcc'),triplet='x86_64-alpine-linux-musl',version='16.2.0';
   if(cp.execFileSync(gcc,['-dumpmachine'],{encoding:'utf8'}).trim()!==triplet||
      cp.execFileSync(gcc,['-dumpfullversion'],{encoding:'utf8'}).trim()!==version)
    throw Error('unpinned typed pointer linker');
   const links=JSON.parse(read('links.json','utf8')), elfTypes={dyn:0,exec:0};
   let mapped=0;
   for(const {names,parts,driver,pie,status,args,high=false} of links){
    const exe=p.join(out,tag+'-linked');
    const flags=verifyELF&&pie==='no-pie'?['-static','-no-pie']:['-'+pie];
    if(high&&(!verifyELF||pie!=='no-pie'))throw Error('invalid mapped test link');
    if(verifyELF)flags.push('-Wl,-z,text');
    if(high)flags.push('-Wl,--section-start=.proof_high=0x100000000');
    cp.execFileSync(gcc,['--sysroot='+oracle,'-B'+p.join(oracle,'usr/libexec/gcc',triplet,version)+'/',
       '-B'+p.join(oracle,'usr/bin')+'/',...flags,p.join(dir,(high?'high':'driver')+driver+'.o'),
       ...names.map((n,i)=>parts[i]==='unit.o'?objects.get(n):p.join(dir,n,parts[i])),
       '-o',exe]);
    if(verifyELF){
     const img=fs.readFileSync(exe),dyn=pie==='pie';
     if(!img.subarray(0,6).equals(Buffer.from('7f454c460201','hex'))||
        img.readUInt16LE(16)!==(dyn?3:2)||img.readUInt16LE(18)!==62)
       throw Error('unexpected ELF type for '+pie);
     elfTypes[dyn?'dyn':'exec']++;
     if(high){
      const info=cp.execFileSync(p.join(oracle,'usr/bin/readelf'),['-W','-S','-l','-d',exe],{encoding:'utf8'});
      if(img.length>=128*1024||info.includes('TEXTREL')||!/GNU_STACK .* RW\s+/.test(info)||
         !/\.proof_high\s+PROGBITS\s+0*100000000\s+[0-9a-f]+\s+0*30\s+/.test(info)||
         !/LOAD\s+0x[0-9a-f]+\s+0x0*100000000\s+0x0*100000000\s+0x0*30\s+0x0*30\s+RW\s+/.test(info))
        throw Error('unexpected high address test segment');
      mapped++;
     }
    }
    const r=cp.spawnSync(exe,args,{timeout:10000});
    const want=status?Buffer.alloc(0):read(high?'expected-high.stdout':'expected.stdout');
    if(r.status!==status||!r.stdout.equals(want)||r.stderr.length)
     throw Error('linked typed pointer: '+names.join(',')+' '+r.status);
   }
   return {...JSON.parse(read('native.json','utf8')),workerLinks:links.length,rawReuse:raw,
           ...(verifyELF?{workerElfTypes:elfTypes,workerMappedHigh:mapped}:{})};
  };
  const mutableResults=process.env.MUTABLE_RESULT_ORACLE_ARTIFACTS;
  if(mutableResults)results.mutableResults=await replayBorrowedPointer(mutableResults,'mutable-result');
  const wordOut=process.env.WORD_OUT_ORACLE_ARTIFACTS;
  if(wordOut)results.wordOut=await replayBorrowedPointer(wordOut,'word-out');
  const mutableLocal=process.env.MUTABLE_LOCAL_ORACLE_ARTIFACTS;
  if(mutableLocal)results.mutableLocal=await replayBorrowedPointer(mutableLocal,'mutable-local');
  const pointerChoice=process.env.POINTER_CHOICE_ORACLE_ARTIFACTS;
  if(pointerChoice)results.pointerChoice=await replayBorrowedPointer(pointerChoice,'pointer-choice');
  const pointerIf=process.env.POINTER_IF_ORACLE_ARTIFACTS;
  if(pointerIf)results.pointerIf=await replayBorrowedPointer(pointerIf,'pointer-if',true);
  const pointerAssign=process.env.POINTER_ASSIGN_ORACLE_ARTIFACTS;
  if(pointerAssign)results.pointerAssign=await replayBorrowedPointer(pointerAssign,'pointer-assign',true);
  const localByteIndex=process.env.LOCAL_BYTE_INDEX_ORACLE_ARTIFACTS;
  if(localByteIndex)results.localByteIndex=await replayBorrowedPointer(localByteIndex,'local-byte-index',true);
  const qwordPostfix=process.env.QWORD_POSTFIX_ORACLE_ARTIFACTS;
  if(qwordPostfix)results.qwordPostfix=await replayBorrowedPointer(qwordPostfix,'qword-postfix',true);
  const qwordForUpdate=process.env.QWORD_FOR_UPDATE_ORACLE_ARTIFACTS;
  if(qwordForUpdate)results.qwordForUpdate=await replayBorrowedPointer(qwordForUpdate,'qword-for-update',true);
  const charViewOffset=process.env.CHAR_VIEW_OFFSET_ORACLE_ARTIFACTS;
  if(charViewOffset)results.charViewOffset=await replayBorrowedPointer(charViewOffset,'char-view-offset',true);
  const constCharView=process.env.CONST_CHAR_VIEW_ORACLE_ARTIFACTS;
  if(constCharView)results.constCharView=await replayBorrowedPointer(constCharView,'const-char-view',true);
  const pointerCarrier=process.env.POINTER_CARRIER_ORACLE_ARTIFACTS;
  if(pointerCarrier){
   const {cases,replay}=preprocessingCases(pointerCarrier), byName=new Map(cases.map(x=>[x.name,x]));
   const objects=new Map();
   const keep=(name,r)=>{
    const path=p.join(out,'pointer-'+name+'.o');
    fs.writeFileSync(path,Buffer.from(r.owned));objects.set(name,path);
   };
   const initial=await replay(byName.get('header'),true);
   keep('header',initial);
   for(const c of cases){
    if(['header','edited','old-lane'].includes(c.name))continue;
    const r=await replay(c);
    if(r.owned)keep(c.name,r);
   }
   const edited=await replay(byName.get('edited'));
   keep('edited',edited);
   const restored=await replay(byName.get('header'));
   const scalar=await replay(byName.get('old-lane'));
   keep('old-lane',scalar);
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(initial.owned))||!held.equals(Buffer.from(restored.owned))||
      held.equals(Buffer.from(edited.owned))||initial.text!==restored.text||
      !Buffer.from(scalar.owned).equals(fs.readFileSync(objects.get('original'))))
    throw Error('pointer carrier replay lost an owned object or stale type/origin state');
   const local=await replay(byName.get('local-header'),true);
   await replay(byName.get('local-late'));
   const localEdit=await replay(byName.get('local-edited'));
   const localRestore=await replay(byName.get('local-header'));
   const localHeld=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!localHeld.equals(Buffer.from(local.owned))||!localHeld.equals(Buffer.from(localRestore.owned))||
      localHeld.equals(Buffer.from(localEdit.owned))||local.text!==localRestore.text)
    throw Error('local pointer carrier replay lost prior owned output or retained stale origin');
   const uchar=await replay(byName.get('uchar-header'),true);
   for(const name of ['uchar-rebound-signed','uchar-rebound-absent'])await replay(byName.get(name));
   const ucharEdit=await replay(byName.get('uchar-edited'));
   const ucharRestore=await replay(byName.get('uchar-header'));
   await replay(byName.get('local-original')); // plain char after restored U8
   const ucharHeld=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!ucharHeld.equals(Buffer.from(uchar.owned))||!ucharHeld.equals(Buffer.from(ucharRestore.owned))||
      ucharHeld.equals(Buffer.from(ucharEdit.owned))||uchar.text!==ucharRestore.text)
    throw Error('unsigned-char pointer replay retained a stale typedef or lost an owned result');
   const links=JSON.parse(fs.readFileSync(p.join(pointerCarrier,'links.json'),'utf8'));
   for(const {name,cases:names,references,driver,args,status,stdout} of links){
    const exe=p.join(out,'verify-pointer-'+name);
    cp.execFileSync(process.env.CC||'cc',[p.join(pointerCarrier,driver+'.o'),
       ...names.map(n=>objects.get(n)),...references.map(n=>p.join(pointerCarrier,n)),'-o',exe]);
    const r=cp.spawnSync(exe,args,{timeout:10000,maxBuffer:1024*1024});
    if(r.error||r.status!==status||r.stderr.length||
       !r.stdout.equals(fs.readFileSync(p.join(pointerCarrier,stdout))))
     throw Error('linked pointer carrier differs: '+name);
   }
   const record=JSON.parse(fs.readFileSync(p.join(pointerCarrier,'native.json'),'utf8'));
   const localLinks=links.filter(x=>x.driver==='local-driver').length;
   const ucharLinks=links.filter(x=>x.driver.startsWith('uchar-')).length;
   if(cases.length!==record.fixtures+record.local.fixtures+record.uchar.fixtures||
      localLinks!==record.local.workerPlannedLinks||ucharLinks!==record.uchar.workerPlannedLinks||
      links.length-localLinks-ucharLinks!==record.linkCombinations)
    throw Error('pointer carrier proof coverage differs');
   results.pointerCarrier={...record,workerLinked:links.length-localLinks-ucharLinks,
    heldAcrossRejectAndRestore:true,
    local:{...record.local,workerLinked:localLinks,heldAcrossRejectAndRestore:true},
    uchar:{...record.uchar,workerLinked:ucharLinks,heldAcrossRejectAndRestore:true}};
  }
  const byteIndex=process.env.BYTE_INDEX_ORACLE_ARTIFACTS;
  if(byteIndex){
   const {cases,replay}=preprocessingCases(byteIndex), byName=new Map(cases.map(x=>[x.name,x]));
   const objectPaths=new Map(), ask=(name,hold=false)=>replay(byName.get(name),hold);
   const first=await ask('header',true);
   for(const row of cases){
    if(row.name==='header')continue;
    const r=await replay(row);
    if(!r.owned)continue;
    const path=p.join(out,'byte-index-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(r.owned));objectPaths.set(row.name,path);
   }
   const oldWords=await ask('old-words'), restored=await ask('header');
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(first.owned))||!held.equals(Buffer.from(restored.owned))||
      !held.equals(fs.readFileSync(objectPaths.get('original')))||
      held.equals(fs.readFileSync(objectPaths.get('edited')))||first.text!==restored.text||
      !Buffer.from(oldWords.owned).equals(fs.readFileSync(objectPaths.get('old-words'))))
    throw Error('byte read replay lost prior owned output or retained stale source/scope');
   const links=JSON.parse(fs.readFileSync(p.join(byteIndex,'links.json'),'utf8'));
   const expected=fs.readFileSync(p.join(byteIndex,'expected.stdout'));
   for(const {name,parts,args,status} of links){
    const exe=p.join(out,'verify-byte-index-'+name);
    cp.execFileSync(process.env.CC||'cc',[p.join(byteIndex,'driver.o'),
       ...parts.map(([c,o])=>o==='unit.o'?objectPaths.get(c):p.join(byteIndex,c,o)),'-o',exe]);
    const r=cp.spawnSync(exe,args,{timeout:10000});
    if(r.error||r.status!==status||r.stderr.length||
       !r.stdout.equals(status?Buffer.alloc(0):expected))
     throw Error('linked byte read differs: '+name);
   }
   const rawSrc=Object.fromEntries([
    ['valid','original','unit.c'],['wrong','header-invalid','subject.h'],['old','old-words','unit.c'],
   ].map(([key,c,f])=>[key,fs.readFileSync(p.join(byteIndex,c,f),'utf8')]));
   const raw=await page.evaluate(async source=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buffer=e.memory.buffer,mem=new Uint8Array(buffer);
    const inAt=e.compiler_input(),outAt=e.compiler_output(),cap=512*1024;
    const encode=new TextEncoder(),decode=new TextDecoder();
    const call=text=>{const bytes=encode.encode(text);mem.set(bytes,inAt);return e.compiler_run(bytes.length);};
    const hash=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(outAt,outAt+n)))]
                           .map(b=>b.toString(16).padStart(2,'0')).join('');
    const n=call(source.valid);
    if(!n||e.compiler_error())throw Error('raw byte read did not compile');
    const good=await hash(n), all=await hash(cap);
    if(call(source.wrong)!==0||e.compiler_error_at()!==source.wrong.indexOf('p[1]')+3)
     throw Error('raw byte read accepted a signed index or lost first error');
    const at=e.compiler_error();
    if(!at||decode.decode(mem.subarray(at,mem.indexOf(0,at)))!=='byte read requires an unsigned int index'||
       await hash(cap)!==all)
     throw Error('raw byte read touched prior output on a pre-publication type error');
    const old=call(source.old);
    if(!old||e.compiler_error())throw Error('ordinary scalar array and forwarding no longer compile');
    const oldSha=await hash(old);
    if(call(source.valid)!==n||e.compiler_error()||await hash(n)!==good||
       e.memory.buffer!==buffer||e.compiler_input()!==inAt||e.compiler_output()!==outAt)
     throw Error('raw byte read restoration or public view changed');
    return {good,oldSha,pages:buffer.byteLength/65536,preserved:cap};
   },rawSrc);
   if(raw.good!==h(held)||raw.oldSha!==h(Buffer.from(oldWords.owned))||raw.pages!==61)
    throw Error('raw byte read/old array object differs from Worker/CLI');
   const record=JSON.parse(fs.readFileSync(p.join(byteIndex,'native.json'),'utf8'));
   if(cases.length!==record.fixtures||links.length!==record.linkedWorkerCases)
    throw Error('byte read proof coverage differs');
   results.byteIndex={...record,workerLinked:links.length,heldAcrossRejectAndRestore:true,raw};
  }
  const byteOffset=process.env.BYTE_OFFSET_ORACLE_ARTIFACTS;
  if(byteOffset){
   const {cases,replay}=preprocessingCases(byteOffset), byName=new Map(cases.map(x=>[x.name,x]));
   const objects=new Map(), ask=(name,hold=false)=>replay(byName.get(name),hold);
   const first=await ask('header',true);
   for(const row of cases){
    if(row.name==='header')continue;
    const result=await replay(row);
    if(!result.owned)continue;
    const path=p.join(out,'byte-offset-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(result.owned));objects.set(row.name,path);
   }
   const restored=await ask('header');
   const owned=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!owned.equals(Buffer.from(first.owned))||!owned.equals(Buffer.from(restored.owned))||
      !owned.equals(fs.readFileSync(objects.get('original')))||
      owned.equals(fs.readFileSync(objects.get('edited')))||first.text!==restored.text)
    throw Error('direct byte offset lost a prior owned object or retained a stale source');
   const links=JSON.parse(fs.readFileSync(p.join(byteOffset,'links.json'),'utf8'));
   const expected=fs.readFileSync(p.join(byteOffset,'expected.stdout'));
   for(const {name,parts,args,status} of links){
    const exe=p.join(out,'verify-byte-offset-'+name);
    cp.execFileSync(process.env.CC||'cc',[p.join(byteOffset,'driver.o'),
       ...parts.map(([c,o])=>o==='unit.o'?objects.get(c):p.join(byteOffset,c,o)),'-o',exe]);
    const r=cp.spawnSync(exe,args,{timeout:10000});
    if(r.error||r.status!==status||r.stderr.length||
       !r.stdout.equals(status?Buffer.alloc(0):expected))
     throw Error('linked byte offset differs: '+name);
   }
   const source=Object.fromEntries([
    ['good','original','unit.i'],['bad','chain','subject.h'],['old','hold','unit.i']
   ].map(([k,c,f])=>[k,fs.readFileSync(p.join(byteOffset,c,f),'utf8')]));
   const raw=await page.evaluate(async src=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buffer=e.memory.buffer,mem=new Uint8Array(buffer);
    const inAt=e.compiler_input(),outAt=e.compiler_output(),cap=512*1024;
    const enc=new TextEncoder(),dec=new TextDecoder();
    const call=text=>{const bytes=enc.encode(text);mem.set(bytes,inAt);return e.compiler_run(bytes.length);};
    const hash=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(outAt,outAt+n)))]
                         .map(b=>b.toString(16).padStart(2,'0')).join('');
    const n=call(src.good);
    if(!n||e.compiler_error())throw Error('raw direct offset did not compile');
    const sha=await hash(n),all=await hash(cap);
    const chain=src.bad.indexOf('p+i+2u')+3;
    if(call(src.bad)!==0||e.compiler_error_at()!==chain)
     throw Error('raw pointer chain accepted or wrong first error');
    const why=e.compiler_error();
    if(!why||dec.decode(mem.subarray(why,mem.indexOf(0,why)))!=='expected an integer value'||await hash(cap)!==all)
     throw Error('raw invalid offset touched prior bytes');
    const m=call(src.old);
    if(!m||e.compiler_error())throw Error('old halfword copy no longer compiles');
    const oldSha=await hash(m);
    if(call(src.good)!==n||e.compiler_error()||await hash(n)!==sha||
       e.memory.buffer!==buffer||e.compiler_input()!==inAt||e.compiler_output()!==outAt)
     throw Error('raw offset replay lost an old handle, view or owned product');
    return {sha,oldSha,pages:buffer.byteLength/65536,retained:cap};
   },source);
   const record=JSON.parse(fs.readFileSync(p.join(byteOffset,'native.json'),'utf8'));
   if(raw.sha!==record.objectSHA||raw.sha!==h(owned)||raw.oldSha!==h(fs.readFileSync(objects.get('hold')))||
      raw.pages!==61||cases.length!==record.fixtures||links.length!==record.workerLinks)
    throw Error('byte offset release proof, artifact or counts differ');
   results.byteOffset={...record,workerLinked:links.length,heldAcrossRejectAndRestore:true,raw};
  }
  const lastSlash=process.env.LAST_SLASH_ORACLE_ARTIFACTS;
  if(lastSlash){
   const {cases,replay}=preprocessingCases(lastSlash), byName=new Map(cases.map(row=>[row.name,row]));
   const objects=new Map(), ask=(name,hold=false)=>replay(byName.get(name),hold);
   const original=await ask('header',true);
   for(const row of cases){
    if(row.name==='header')continue;
    const r=await replay(row);
    if(!r.owned)continue;
    const path=p.join(out,'last-slash-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(r.owned));objects.set(row.name,path);
   }
   const restored=await ask('header'), owned=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!owned.equals(Buffer.from(original.owned))||!owned.equals(Buffer.from(restored.owned))||
      !owned.equals(fs.readFileSync(objects.get('original')))||
      owned.equals(fs.readFileSync(objects.get('edited')))||original.text!==restored.text)
    throw Error('last slash edit/reject/restore lost old output or reused stale input');
   const links=JSON.parse(fs.readFileSync(p.join(lastSlash,'links.json'),'utf8'));
   const expected=fs.readFileSync(p.join(lastSlash,'expected.stdout'));
   for(const {name,parts,args,status} of links){
    const app=p.join(out,'verify-last-slash-'+name);
    cp.execFileSync(process.env.CC||'cc',[p.join(lastSlash,'driver.o'),
       ...parts.map(([c,o])=>o==='unit.o'?objects.get(c):p.join(lastSlash,c,o)),'-o',app]);
    const r=cp.spawnSync(app,args,{timeout:10000});
    if(r.error||r.status!==status||r.stderr.length||!r.stdout.equals(status?Buffer.alloc(0):expected))
     throw Error('linked last slash differs: '+name);
   }
   for(const row of cases.filter(row=>row.driver)){
    const app=p.join(out,'verify-last-slash-'+row.name);
    cp.execFileSync(process.env.CC||'cc',[p.join(lastSlash,row.name,row.driver),objects.get(row.name),'-o',app]);
    cp.execFileSync(app);
   }
   const source=Object.fromEntries([
    ['good','original'],['bad','offset-chain'],['old','hold']
   ].map(([key,c])=>[key,fs.readFileSync(p.join(lastSlash,c,'unit.i'),'utf8')]));
   const raw=await page.evaluate(async src=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buffer=e.memory.buffer,mem=new Uint8Array(buffer);
    const inAt=e.compiler_input(),outAt=e.compiler_output(),cap=512*1024;
    const enc=new TextEncoder(),dec=new TextDecoder();
    const call=text=>{const bytes=enc.encode(text);mem.set(bytes,inAt);return e.compiler_run(bytes.length);};
    const hash=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(outAt,outAt+n)))]
                         .map(b=>b.toString(16).padStart(2,'0')).join('');
    const n=call(src.good);
    if(!n||e.compiler_error())throw Error('raw last slash did not compile');
    const sha=await hash(n),whole=await hash(cap);
    const tail=src.bad.indexOf('p+n+1')+3;
    if(tail<3||call(src.bad)!==0||e.compiler_error_at()!==tail)
     throw Error('raw signed pointer chain accepted or wrong first error');
    const why=e.compiler_error();
    if(!why||dec.decode(mem.subarray(why,mem.indexOf(0,why)))!=='expected an integer value'||
       await hash(cap)!==whole)
     throw Error('raw refused signed pointer chain touched prior output');
    const m=call(src.old);
    if(!m||e.compiler_error())throw Error('old line mask no longer compiles');
    const oldSha=await hash(m);
    if(call(src.good)!==n||e.compiler_error()||await hash(n)!==sha||
       e.memory.buffer!==buffer||e.compiler_input()!==inAt||e.compiler_output()!==outAt)
     throw Error('raw last slash did not restore previous view and bytes');
    return {sha,oldSha,pages:buffer.byteLength/65536,retained:cap};
   },source);
   const record=JSON.parse(fs.readFileSync(p.join(lastSlash,'native.json'),'utf8'));
   if(raw.sha!==record.objectSHA||raw.sha!==h(owned)||
      raw.oldSha!==h(fs.readFileSync(objects.get('hold')))||raw.pages!==61||
      cases.length!==record.fixtures||links.length+cases.filter(r=>r.driver).length!==record.workerLinks)
    throw Error('actual last slash proof count, scope or object mismatch');
   results.lastSlash={...record,workerLinked:record.workerLinks,heldAcrossRejectAndRestore:true,raw};
  }
  const forUpdate=process.env.FOR_UPDATE_ORACLE_ARTIFACTS;
  if(forUpdate){
   const {cases,replay}=preprocessingCases(forUpdate), byName=new Map(cases.map(row=>[row.name,row]));
   const objects=new Map(), ask=(name,hold=false)=>replay(byName.get(name),hold);
   const original=await ask('header',true);
   for(const row of cases){
    if(row.name==='header')continue;
    const r=await replay(row);
    if(!r.owned)continue;
    const path=p.join(out,'for-update-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(r.owned));objects.set(row.name,path);
   }
   const restored=await ask('header'), owned=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!owned.equals(Buffer.from(original.owned))||!owned.equals(Buffer.from(restored.owned))||
      !owned.equals(fs.readFileSync(objects.get('original')))||
      owned.equals(fs.readFileSync(objects.get('edited')))||original.text!==restored.text)
    throw Error('for update edit/reject/restore lost old output or reused stale input');
   const links=JSON.parse(fs.readFileSync(p.join(forUpdate,'links.json'),'utf8'));
   const expected=fs.readFileSync(p.join(forUpdate,'expected.stdout'));
   for(const {name,parts,args,status} of links){
    const app=p.join(out,'verify-for-update-'+name);
    cp.execFileSync(process.env.CC||'cc',[p.join(forUpdate,'driver.o'),
       ...parts.map(([c,o])=>o==='unit.o'?objects.get(c):p.join(forUpdate,c,o)),'-o',app]);
    const r=cp.spawnSync(app,args,{timeout:10000});
    if(r.error||r.status!==status||r.stderr.length||!r.stdout.equals(status?Buffer.alloc(0):expected))
     throw Error('linked for update differs: '+name);
   }
   const source=Object.fromEntries([
    ['good','original'],['bad','one-128'],['old','hold']
   ].map(([key,c])=>[key,fs.readFileSync(p.join(forUpdate,c,'unit.i'),'utf8')]));
   const raw=await page.evaluate(async src=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buffer=e.memory.buffer,mem=new Uint8Array(buffer);
    const inAt=e.compiler_input(),outAt=e.compiler_output(),cap=512*1024;
    const enc=new TextEncoder(),dec=new TextDecoder();
    const call=text=>{const bytes=enc.encode(text);mem.set(bytes,inAt);return e.compiler_run(bytes.length);};
    const hash=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(outAt,outAt+n)))]
                         .map(b=>b.toString(16).padStart(2,'0')).join('');
    const n=call(src.good);
    if(!n||e.compiler_error())throw Error('raw for update did not compile');
    const sha=await hash(n),whole=await hash(cap);
    const tail=src.bad.indexOf('p+=128)')+'p+=128'.length;
    if(tail<6||call(src.bad)!==0||e.compiler_error_at()!==tail)
     throw Error('raw out-of-profile stride accepted or wrong first error');
    const why=e.compiler_error();
    if(!why||dec.decode(mem.subarray(why,mem.indexOf(0,why)))!=='assignment needs a writable lvalue'||
       await hash(cap)!==whole)
     throw Error('raw refused byte step touched prior output');
    const m=call(src.old);
    if(!m||e.compiler_error())throw Error('old slash scan no longer compiles');
    const oldSha=await hash(m);
    if(call(src.good)!==n||e.compiler_error()||await hash(n)!==sha||
       e.memory.buffer!==buffer||e.compiler_input()!==inAt||e.compiler_output()!==outAt)
     throw Error('raw for update did not restore previous view and bytes');
    return {sha,oldSha,pages:buffer.byteLength/65536,retained:cap};
   },source);
   const record=JSON.parse(fs.readFileSync(p.join(forUpdate,'native.json'),'utf8'));
   if(raw.sha!==record.objectSHA||raw.sha!==h(owned)||
      raw.oldSha!==h(fs.readFileSync(objects.get('hold')))||raw.pages!==61||
      cases.length!==record.fixtures||links.length!==record.workerLinks)
    throw Error('actual for update proof count, scope or object mismatch');
   results.forUpdate={...record,workerLinked:links.length,heldAcrossRejectAndRestore:true,raw};
  }
  const plainChar=process.env.PLAIN_CHAR_ORACLE_ARTIFACTS;
  if(plainChar){
   const {cases,replay}=preprocessingCases(plainChar), byName=new Map(cases.map(row=>[row.name,row]));
   const objects=new Map(), ask=(name,hold=false)=>replay(byName.get(name),hold);
   const original=await ask('header',true);
   for(const row of cases){
    if(row.name==='header')continue;
    const r=await replay(row);
    if(!r.owned)continue;
    const path=p.join(out,'plain-char-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(r.owned));objects.set(row.name,path);
   }
   const restored=await ask('header'), owned=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!owned.equals(Buffer.from(original.owned))||!owned.equals(Buffer.from(restored.owned))||
      !owned.equals(fs.readFileSync(objects.get('original')))||
      owned.equals(fs.readFileSync(objects.get('edited')))||original.text!==restored.text)
    throw Error('plain char edit/reject/restore lost old output or reused stale input');
   const links=JSON.parse(fs.readFileSync(p.join(plainChar,'links.json'),'utf8'));
   const expected=fs.readFileSync(p.join(plainChar,'expected.stdout'));
   for(const {name,parts,args,status} of links){
    const app=p.join(out,'verify-plain-char-'+name);
    cp.execFileSync(process.env.CC||'cc',[p.join(plainChar,'driver.o'),
       ...parts.map(([c,o])=>o==='unit.o'?objects.get(c):p.join(plainChar,c,o)),'-o',app]);
    const r=cp.spawnSync(app,args,{timeout:10000});
    if(r.error||r.status!==status||r.stderr.length||!r.stdout.equals(status?Buffer.alloc(0):expected))
     throw Error('linked plain char differs: '+name);
   }
   const source=Object.fromEntries([
    ['good','original'],['bad','read-post-operand'],['old','hold']
   ].map(([key,c])=>[key,fs.readFileSync(p.join(plainChar,c,'unit.i'),'utf8')]));
   const raw=await page.evaluate(async src=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buffer=e.memory.buffer,mem=new Uint8Array(buffer);
    const inAt=e.compiler_input(),outAt=e.compiler_output(),cap=512*1024;
    const enc=new TextEncoder(),dec=new TextDecoder();
    const call=text=>{const bytes=enc.encode(text);mem.set(bytes,inAt);return e.compiler_run(bytes.length);};
    const hash=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(outAt,outAt+n)))]
                         .map(b=>b.toString(16).padStart(2,'0')).join('');
    const n=call(src.good);
    if(!n||e.compiler_error())throw Error('raw plain char did not compile');
    const sha=await hash(n),whole=await hash(cap);
    const tail=src.bad.indexOf('*p++');
    if(tail<0||call(src.bad)!==0||e.compiler_error_at()!==tail)
     throw Error('raw computed byte operand accepted or wrong first error');
    const why=e.compiler_error();
    if(!why||dec.decode(mem.subarray(why,mem.indexOf(0,why)))!=='unsupported or missing expression'||
       await hash(cap)!==whole)
     throw Error('raw refused computed operand touched prior output');
    const m=call(src.old);
    if(!m||e.compiler_error())throw Error('prior eq/eqi no longer compile');
    const oldSha=await hash(m);
    if(call(src.good)!==n||e.compiler_error()||await hash(n)!==sha||
       e.memory.buffer!==buffer||e.compiler_input()!==inAt||e.compiler_output()!==outAt)
     throw Error('raw plain char did not restore previous view and bytes');
    return {sha,oldSha,pages:buffer.byteLength/65536,retained:cap};
   },source);
   const record=JSON.parse(fs.readFileSync(p.join(plainChar,'native.json'),'utf8'));
   if(raw.sha!==record.objectSHA||raw.sha!==h(owned)||
      raw.oldSha!==h(fs.readFileSync(objects.get('hold')))||raw.pages!==61||
      cases.length!==record.fixtures||links.length!==record.workerLinks)
    throw Error('actual plain char proof count, scope or object mismatch');
   results.plainChar={...record,workerLinked:links.length,heldAcrossRejectAndRestore:true,raw};
  }
  const slen=process.env.SLEN_ORACLE_ARTIFACTS;
  if(slen){
   const {cases,replay}=preprocessingCases(slen), objects=new Map();
   const read=(file,encoding)=>fs.readFileSync(p.join(slen,file),encoding);
   const whole=cases.find(row=>row.name==='whole');
   const before=await replay(whole,true);
   for(const row of cases){
    const r=row===whole?before:await replay(row);
    if(!r.owned)continue;
    const path=p.join(out,'slen-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(r.owned));objects.set(row.name,path);
   }
   const restored=await replay(whole);
   const owned=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!owned.equals(Buffer.from(before.owned))||!owned.equals(Buffer.from(restored.owned))||
      owned.equals(fs.readFileSync(objects.get('edited')))||before.text!==restored.text)
    throw Error('slen Worker edit/reject/restore or prior owned result mismatch');
   const links=JSON.parse(read('links.json','utf8'));
   for(const {name,driver,args,status} of links){
    const app=p.join(out,'verify-slen-'+name+'-'+status);
    cp.execFileSync(process.env.CC||'cc',[p.join(slen,driver),objects.get(name),'-o',app]);
    const r=cp.spawnSync(app,args,{timeout:10000});
    const expected=status?Buffer.alloc(0):read(name==='bridge'?'bridge.stdout':'length.stdout');
    if(r.error||r.status!==status||r.stderr.length||!r.stdout.equals(expected))
     throw Error('linked pristine word.h or typed cursor proof differs: '+name);
   }
   const inputs=Object.fromEntries([['good','whole'],['bad','local-tail-wide'],['old','blank-control']]
       .map(([k,v])=>[k,read(v+'/unit.i','utf8')]));
   inputs.rejection=JSON.parse(read('raw-rejection.json','utf8'));
   const raw=await page.evaluate(async({good,bad,old,rejection})=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buf=e.memory.buffer,mem=new Uint8Array(buf);
    const inAt=e.compiler_input(),outAt=e.compiler_output(),cap=512*1024;
    const enc=new TextEncoder(),dec=new TextDecoder();
    const compile=text=>{const bytes=enc.encode(text);mem.set(bytes,inAt);return e.compiler_run(bytes.length);};
    const hash=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(outAt,outAt+n)))]
            .map(b=>b.toString(16).padStart(2,'0')).join('');
    const n=compile(good);
    if(!n||e.compiler_error())throw Error('raw whole word.h did not compile');
    const sha=await hash(n),held=mem.slice(outAt,outAt+cap);
    if(compile(bad)!==0||e.compiler_error_at()!==rejection.offset)
     throw Error('raw cursor rejected tail or offset mismatch');
    const why=e.compiler_error();
    if(!why||dec.decode(mem.subarray(why,mem.indexOf(0,why)))!==rejection.reason||
       !held.every((v,i)=>v===mem[outAt+i]))
     throw Error('refused cursor tail altered earlier product or first reason');
    const m=compile(old);
    if(!m||e.compiler_error())throw Error('raw prior word.h control did not compile');
    const oldSha=await hash(m);
    if(compile(good)!==n||e.compiler_error()||await hash(n)!==sha||e.memory.buffer!==buf||
       e.compiler_input()!==inAt||e.compiler_output()!==outAt)
     throw Error('raw pristine object or memory view did not restore');
    return {sha,oldSha,pages:buf.byteLength/65536,retained:cap};
   },inputs);
   const record=JSON.parse(read('native.json','utf8'));
   if(raw.sha!==record.wholeObject||raw.sha!==h(owned)||raw.oldSha!==h(fs.readFileSync(objects.get('blank-control')))||
      raw.pages!==61||cases.length!==record.fixtures||links.length!==record.workerLinks)
    throw Error('slen expected scope, linked count or raw artifact mismatch');
   results.slen={...record,heldAcrossRejectAndRestore:true,raw};
  }
  const callbacks=process.env.BORROWED_CALLBACK_ORACLE_ARTIFACTS;
  if(callbacks){
   const {cases,replay}=preprocessingCases(callbacks);
   const read=(f,encoding)=>fs.readFileSync(p.join(callbacks,f),encoding);
   const subjects=new Map(cases.map(row=>[row.name,row])), objects=new Map();
   const stock=subjects.get('dispatch'), before=await replay(stock,true);
   for(const row of cases){
    const result=row===stock?before:await replay(row);
    if(!result.owned)continue;
    const path=p.join(out,'callback-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(result.owned));objects.set(row.name,path);
   }
   const restored=await replay(stock);
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(before.owned))||!held.equals(Buffer.from(restored.owned))||
      held.equals(read('edited/unit.o'))||before.text!==restored.text)
    throw Error('callback request reuse kept a stale dispatch or changed prior owned bytes');
   const links=JSON.parse(read('links.json','utf8'));
   for(const [i,{name,driver,peer,abi,args,status}] of links.entries()){
    const app=p.join(out,'verify-borrowed-callback-'+i);
    const peers=!peer?[]:[peer==='unit.o'?objects.get('peer'):p.join(callbacks,'peer',peer)];
    cp.execFileSync(process.env.CC||'cc',['-'+abi,p.join(callbacks,driver),objects.get(name),...peers,'-o',app]);
    const r=cp.spawnSync(app,args,{timeout:10000});
    const expected=status?Buffer.alloc(0):read(name==='pressure'?'pressure.stdout':'line.stdout');
    if(r.error||r.status!==status||r.stderr.length||!r.stdout.equals(expected))
     throw Error('typed Worker callback/link evidence differs: '+i);
   }
   const raw=await page.evaluate(async({before,noCallback,cases})=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buffer=e.memory.buffer,mem=new Uint8Array(buffer),cap=512*1024;
    const input=e.compiler_input(),out=e.compiler_output(),enc=new TextEncoder(),dec=new TextDecoder();
    const check=(ok,s)=>{if(!ok)throw Error(s);};
    const compile=s=>{const bytes=enc.encode(s);mem.set(bytes,input);return e.compiler_run(bytes.length);};
    const sha=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(out,out+n)))]
        .map(b=>b.toString(16).padStart(2,'0')).join('');
    const n=compile(before);
    check(n>0&&!e.compiler_error(),'raw callback dispatch');
    const original=await sha(n), held=mem.slice(out,out+cap);
    for(const row of cases){
     const result=compile(row.text), error=e.compiler_error();
     check(!result&&e.compiler_error_at()===row.at&&
           dec.decode(mem.subarray(error,mem.indexOf(0,error)))===row.why,'raw callback first position: '+row.name);
     check(held.every((v,i)=>v===mem[out+i]),'raw callback failure lost a previous output: '+row.name);
    }
    const m=compile(noCallback);
    check(m>0&&!e.compiler_error(),'raw noncallback peer after refusals');
    const peer=await sha(m);
    check(compile(before)===n&&!e.compiler_error()&&await sha(n)===original&&
          buffer===e.memory.buffer&&input===e.compiler_input()&&out===e.compiler_output(),'raw callback restore');
    return {original,peer,early:cases.length,retained:cap,pages:buffer.byteLength/65536};
   },{before:read('dispatch/unit.i','utf8'),noCallback:read('peer/unit.i','utf8'),cases:JSON.parse(read('raw.json','utf8'))});
   const verified=JSON.parse(read('native.json','utf8'));
   if(raw.original!==verified.dispatchSHA||raw.peer!==verified.peerSHA||raw.pages!==61||
       cases.length!==verified.fixtures||links.length!==verified.workerLinks)
    throw Error('native/Worker callback scope, ABI or retention mismatch');
   results.borrowedCallbacks={...verified,heldAcrossRejectAndRestore:true,raw};
  }
  const literalArguments=process.env.STRING_ARGUMENT_ORACLE_ARTIFACTS;
  if(literalArguments){
   const {cases,replay}=preprocessingCases(literalArguments);
   const read=(file,encoding)=>fs.readFileSync(p.join(literalArguments,file),encoding);
   const byName=new Map(cases.map(row=>[row.name,row]));
   const stock=byName.get('quoted'), before=await replay(stock,true), objects=new Map();
   for(const row of cases){
    const result=row===stock?before:await replay(row);
    if(!result.owned||!['original','quoted','edited','bridge'].includes(row.name))continue;
    const path=p.join(out,'string-args-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(result.owned));objects.set(row.name,path);
   }
   const after=await replay(stock), owned=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!owned.equals(Buffer.from(before.owned))||!owned.equals(Buffer.from(after.owned))||
      owned.equals(read('edited/unit.o'))||before.text!==after.text)
    throw Error('literal kept stale source or changed a prior owned object');
   const links=JSON.parse(read('links.json','utf8'));
   for(const [i,{name,driver,placement,args,status}] of links.entries()){
    const app=p.join(out,'verify-string-args-'+i);
    cp.execFileSync(process.env.CC||'cc',['-'+placement,p.join(literalArguments,driver),objects.get(name),'-o',app]);
    const r=cp.spawnSync(app,args,{timeout:10000});
    const expected=status?Buffer.alloc(0):read(name==='bridge'?'bridge.stdout':'original.stdout');
    if(r.error||r.status!==status||r.stderr.length||!r.stdout.equals(expected))
     throw Error('linked literal argument bytes, identity or effects mismatch: '+name);
   }
   const proof=JSON.parse(read('raw.json','utf8'));
   proof.late.text=read('serialize-over/unit.c','utf8');
   const raw=await page.evaluate(async({proof,before,noLiteral})=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buf=e.memory.buffer,mem=new Uint8Array(buf),cap=512*1024;
    const input=e.compiler_input(),output=e.compiler_output();
    const enc=new TextEncoder(),dec=new TextDecoder();
    const check=(ok,label)=>{if(!ok)throw Error(label);};
    const run=text=>{const given=enc.encode(text);mem.set(given,input);return e.compiler_run(given.length);};
    const sha=async length=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(output,output+length)))]
        .map(b=>b.toString(16).padStart(2,'0')).join('');
    const why=()=>{
     const p=e.compiler_error();return p?dec.decode(mem.subarray(p,mem.indexOf(0,p))):null;
    };
    const n=run(before);
    check(n>0&&!why(),'raw original literal');
    const original=await sha(n),held=mem.slice(output,output+cap);
    for(const cell of proof.early) {
     check(run(cell.text)===0&&e.compiler_error_at()===cell.at&&why()===cell.why,
           'raw early literal cap or scope: '+cell.name);
     check(held.every((b,i)=>b===mem[output+i]),'raw early changed prior bytes: '+cell.name);
    }
    const m=run(proof.phase4.text);
    check(m>0&&!why()&&await sha(m)===proof.phase4.objectSHA,'raw consumes already-preprocessed text');
    const beforeLate=mem.slice(output,output+cap);
    const late=proof.late;
    check(run(late.text)===0&&e.compiler_error_at()===late.at&&why()===late.why,'raw serialization failure');
    const latePrefixVisible=beforeLate.some((b,i)=>b!==mem[output+i]);
    const l=run(noLiteral);
    check(l>0&&!why(),'raw no-literal after serialization error');
    const old=await sha(l);
    check(run(before)===n&&!why()&&await sha(n)===original&&e.memory.buffer===buf&&
          e.compiler_input()===input&&e.compiler_output()===output,'raw literal-view restore');
    return {original,old,early:proof.early.length,latePrefixVisible,retained:cap,pages:buf.byteLength/65536};
   },{proof,before:read('quoted/unit.i','utf8'),noLiteral:read('hold/unit.i','utf8')});
   const verified=JSON.parse(read('native.json','utf8'));
   if(raw.original!==verified.objectSHA||raw.old!==verified.heldSHA||raw.early!==verified.rawEarly||
      raw.pages!==61||!raw.latePrefixVisible||cases.length!==verified.fixtures||links.length!==verified.workerLinks)
    throw Error('literal exact native/Worker ownership or stage gate');
   results.stringArguments={...verified,heldAcrossRejectAndRestore:true,raw};
  }
  const ld64Copy=process.env.LD64_COPY_ORACLE_ARTIFACTS;
  if(ld64Copy){
   const {cases,replay}=preprocessingCases(ld64Copy);
   const {word,store,half,...record}=JSON.parse(fs.readFileSync(p.join(ld64Copy,'native.json'),'utf8'));
   const byName=new Map(cases.map(x=>[x.name,x])),objectPaths=new Map();
   const request=(key,hold=false)=>replay(byName.get(key),hold);
   const stock=await request('header',true);
   for(const row of cases){
    if(row.name==='header')continue;
    const r=await replay(row);
    if(!r.owned)continue;
    const path=p.join(out,'ld64-copy-'+row.name+'.o');
    fs.writeFileSync(path,Buffer.from(r.owned));objectPaths.set(row.name,path);
   }
   await request('header-invalid');
   await request('no-semi');
   const restored=await request('header');
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(stock.owned))||!held.equals(Buffer.from(restored.owned))||
      !held.equals(fs.readFileSync(objectPaths.get('ld64')))||
      held.equals(fs.readFileSync(objectPaths.get('edited')))||stock.text!==restored.text)
    throw Error('fixed copy kept stale binding/source or lost earlier owned output');
   if(word){
    const first=await request('header32',true);
    await request('word-uint-eight');
    await request('word-uint-missing-semi');
    const edit32=await request('edited32');
    await request('ld64');
    const restored32=await request('header32');
    const held32=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
    if(!held32.equals(Buffer.from(first.owned))||!held32.equals(Buffer.from(restored32.owned))||
       !held32.equals(fs.readFileSync(objectPaths.get('ld32')))||
       held32.equals(Buffer.from(edit32.owned))||first.text!==restored32.text)
     throw Error('fixed word copy held an old width or lost a previous owned result');
   }
   if(store){
    const first=await request('store-header',true);
    await request('store-invalid-header');
    await request('store-missing-semicolon');
    await request('store-const-destination');
    const editStore=await request('store-edited');
    await request('ld32');
    const restoreStore=await request('store-header');
    const heldStore=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
    if(!heldStore.equals(Buffer.from(first.owned))||!heldStore.equals(Buffer.from(restoreStore.owned))||
       !heldStore.equals(fs.readFileSync(objectPaths.get('store64')))||
       heldStore.equals(Buffer.from(editStore.owned))||first.text!==restoreStore.text)
     throw Error('fixed store retained stale type/value or lost a prior owned result');
   }
   if(half){
    const first=await request('half-header',true);
    await request('half-wrong-load-width');
    await request('half-missing-semicolon');
    await request('half-not-widened');
    const editHalf=await request('half-edited');
    await request('ld32');
    await request('store64');
    const restoreHalf=await request('half-header');
    const heldHalf=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
    if(!heldHalf.equals(Buffer.from(first.owned))||!heldHalf.equals(Buffer.from(restoreHalf.owned))||
       !heldHalf.equals(fs.readFileSync(objectPaths.get('half-original')))||
       heldHalf.equals(Buffer.from(editHalf.owned))||first.text!==restoreHalf.text)
     throw Error('fixed halfword lost earlier owned bytes or retained a stale type/value');
   }
   const links=JSON.parse(fs.readFileSync(p.join(ld64Copy,'links.json'),'utf8'));
   for(const {name,parts,args,status,driver='driver.o',stdout='expected.stdout'} of links){
    const exe=p.join(out,'verify-ld64-copy-'+name);
    const expected=fs.readFileSync(p.join(ld64Copy,stdout));
    cp.execFileSync(process.env.CC||'cc',[p.join(ld64Copy,driver),
       ...parts.map(([c,o])=>o==='unit.o'?objectPaths.get(c):p.join(ld64Copy,c,o)),'-o',exe]);
    const r=cp.spawnSync(exe,args,{timeout:10000});
    if(r.error||r.status!==status||r.stderr.length||
       !r.stdout.equals(status?Buffer.alloc(0):expected))
     throw Error('linked fixed copy differs: '+name);
   }
   const source=Object.fromEntries([
    ['good','ld64','unit.c'],['wrongSize','header-invalid','subject.h'],
    ['noSemicolon','no-semi','unit.c'],['old','old-call-and-ctz','unit.c'],
   ].map(([key,c,f])=>[key,fs.readFileSync(p.join(ld64Copy,c,f),'utf8')]));
   if(word){
    source.word=fs.readFileSync(p.join(ld64Copy,'ld32/unit.c'),'utf8');
    source.wordMismatch=fs.readFileSync(p.join(ld64Copy,'word-uint-eight/subject.h'),'utf8');
   }
   if(store){
    source.store=fs.readFileSync(p.join(ld64Copy,'store64/unit.c'),'utf8');
    source.storeWidth=fs.readFileSync(p.join(ld64Copy,'store-invalid-header/subject.h'),'utf8');
    source.storeSemi=fs.readFileSync(p.join(ld64Copy,'store-missing-semicolon/unit.c'),'utf8');
   }
   if(half){
    source.half=fs.readFileSync(p.join(ld64Copy,'half-original/unit.c'),'utf8');
    source.halfWidth=fs.readFileSync(p.join(ld64Copy,'half-wrong-load-width/subject.h'),'utf8');
    source.halfSemi=fs.readFileSync(p.join(ld64Copy,'half-missing-semicolon/unit.c'),'utf8');
   }
   const raw=await page.evaluate(async src=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports,buffer=e.memory.buffer,mem=new Uint8Array(buffer);
    const inAt=e.compiler_input(),outAt=e.compiler_output(),cap=512*1024;
    const enc=new TextEncoder(),dec=new TextDecoder();
    const call=text=>{const bytes=enc.encode(text);mem.set(bytes,inAt);return e.compiler_run(bytes.length);};
    const hash=async n=>[...new Uint8Array(await crypto.subtle.digest('SHA-256',mem.slice(outAt,outAt+n)))]
                           .map(b=>b.toString(16).padStart(2,'0')).join('');
    const n=call(src.good);
    if(!n||e.compiler_error())throw Error('raw fixed copy did not compile');
    const sha=await hash(n),all=await hash(cap);
    for(const [text,where,reason] of [
      [src.wrongSize,src.wrongSize.indexOf(', 7)')+2,'fixed byte copy requires literal size 8'],
      [src.noSemicolon,src.noSemicolon.indexOf('return v'),'expected ; after expression'],
    ]){
     if(call(text)!==0||e.compiler_error_at()!==where)
      throw Error('invalid raw fixed copy accepted or wrong position');
     const err=e.compiler_error();
     if(!err||dec.decode(mem.subarray(err,mem.indexOf(0,err)))!==reason||await hash(cap)!==all)
      throw Error('bad raw fixed copy changed previous bytes or the first error');
    }
    const old=call(src.old);
    if(!old||e.compiler_error())throw Error('old ordinary name resolution failed');
    const oldSha=await hash(old);
    if(call(src.good)!==n||e.compiler_error()||await hash(n)!==sha||
       e.memory.buffer!==buffer||e.compiler_input()!==inAt||e.compiler_output()!==outAt)
     throw Error('raw fixed copy restoration or public view changed');
    const receipt={sha,oldSha,pages:buffer.byteLength/65536,retained:cap};
    if(src.word){
     const count=call(src.word);
     if(!count||e.compiler_error())throw Error('raw width bridge failed');
     const accepted=await hash(count),wordBytes=await hash(cap);
     if(call(src.wordMismatch)!==0||e.compiler_error_at()!==src.wordMismatch.indexOf('&v')+1)
      throw Error('raw opposite-width failure lost its first place');
     const at=e.compiler_error();
     if(!at||dec.decode(mem.subarray(at,mem.indexOf(0,at)))!==
              'fixed byte copy requires & of a mutable unsigned long local'||await hash(cap)!==wordBytes)
      throw Error('raw opposite-width failure changed old output');
     if(call(src.good)!==n||await hash(n)!==sha||call(src.word)!==count||e.compiler_error()||
        await hash(count)!==accepted||e.memory.buffer!==buffer||
        e.compiler_input()!==inAt||e.compiler_output()!==outAt)
      throw Error('raw mixed-width replay lost old bindings/views');
     receipt.word={sha:accepted,retained:cap,mixedWidths:true};
    }
    for(const [key,sizeToken,width] of [['store',', 4)',8],['half',',4)',2]]){
     if(!src[key])continue;
     const m=call(src[key]);
     if(!m||e.compiler_error())throw Error('raw copy did not compile: '+key);
     const accepted=await hash(m),stored=await hash(cap);
     const wrong=src[key+'Width'],semi=src[key+'Semi'];
     for(const [text,where,reason] of [
      [wrong,wrong.indexOf(sizeToken)+sizeToken.length-2,'fixed byte copy requires literal size '+width],
      [semi,semi.lastIndexOf('}'),'expected ; after expression'],
     ]){
      if(call(text)!==0||e.compiler_error_at()!==where)
       throw Error('raw copy accepted bad syntax or lost first position: '+key);
      const at=e.compiler_error();
      if(!at||dec.decode(mem.subarray(at,mem.indexOf(0,at)))!==reason||await hash(cap)!==stored)
       throw Error('raw copy lost previous bytes or changed error: '+key);
     }
     if(call(src.good)!==n||e.compiler_error()||await hash(n)!==sha||
        call(src[key])!==m||e.compiler_error()||await hash(m)!==accepted||
        e.memory.buffer!==buffer||e.compiler_input()!==inAt||e.compiler_output()!==outAt)
      throw Error('raw mixed-width replay lost previous object or stable views: '+key);
     receipt[key]={sha:accepted,retained:cap,loadStoreRestored:true};
    }
    return receipt;
   },source);
   if(raw.sha!==h(held)||raw.oldSha!==h(fs.readFileSync(objectPaths.get('old-call-and-ctz')))||raw.pages!==61)
    throw Error('raw fixed copy/old name artifacts differ from Worker/CLI');
   const wordLinks=links.filter(x=>x.driver==='word-driver.o').length;
   const storeLinks=links.filter(x=>x.driver==='store-driver.o').length;
   const halfLinks=links.filter(x=>x.driver==='half-driver.o').length;
   if(cases.length!==record.fixtures+(word?.fixtures||0)+(store?.fixtures||0)+(half?.fixtures||0)||
      links.length-wordLinks-storeLinks-halfLinks!==record.workerLinks||
      wordLinks!==(word?.workerLinks||0)||storeLinks!==(store?.workerLinks||0)||halfLinks!==(half?.workerLinks||0))
    throw Error('fixed copy proof coverage differs');
   const {word:wordRaw,store:storeRaw,half:halfRaw,...previousRaw}=raw;
   results.fixedLocalCopy={...record,workerLinked:record.workerLinks,heldAcrossRejectAndRestore:true,raw:previousRaw};
   if(word){
    if(wordRaw.sha!==h(fs.readFileSync(objectPaths.get('ld32'))))
     throw Error('raw word object differs from actual Worker/CLI');
    results.fixedWordCopy={...word,workerLinked:wordLinks,heldAcrossRejectAndRestore:true,raw:wordRaw};
   }
   if(store){
    if(storeRaw.sha!==h(fs.readFileSync(objectPaths.get('store64'))))
     throw Error('raw store object differs from actual Worker/CLI');
    results.fixedStore={...store,workerLinked:storeLinks,heldAcrossRejectAndRestore:true,raw:storeRaw};
   }
   if(half){
    if(halfRaw.sha!==h(fs.readFileSync(objectPaths.get('half-original'))))
     throw Error('raw halfword object differs from actual Worker/CLI');
    results.fixedHalfCopy={...half,workerLinked:halfLinks,heldAcrossRejectAndRestore:true,raw:halfRaw};
   }
  }
  const longLong=process.env.LP64_LONG_LONG_ORACLE_ARTIFACTS;
  if(longLong){
   const {cases,replay}=preprocessingCases(longLong), byName=new Map(cases.map(x=>[x.name,x]));
   const runCase=name=>replay(byName.get(name));
   for(const x of cases)await replay(x);
   const stock=await replay(byName.get('posix'),true);
   const edited=await runCase('edited');
   await runCase('typedef-conflict');
   await runCase('pp-expanded-diagnostic');
   await runCase('member-take');
   const restored=await runCase('posix');
   const held=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(!held.equals(Buffer.from(stock.owned))||!held.equals(Buffer.from(restored.owned))||
      held.equals(Buffer.from(edited.owned))||stock.text!==restored.text)
    throw Error('long-long typing or output stayed stale across Worker requests');
   for(const [tag,data,driver,args] of [
       ['limits-base',await runCase('base'),'limits-driver',[]],
       ['limits-posix',restored,'limits-driver',[]],['limits-edited',edited,'limits-driver',['edited']],
       ['matrix',await runCase('matrix'),'matrix-driver',[]]]){
    const object=p.join(out,'long-long-'+tag+'.o'), exe=p.join(out,'verify-long-long-'+tag);
    fs.writeFileSync(object,Buffer.from(data.owned));
    cp.execFileSync(process.env.CC||'cc',[p.join(longLong,driver+'.o'),object,'-o',exe]);
    cp.execFileSync(exe,args);
   }
   const record=JSON.parse(fs.readFileSync(p.join(longLong,'native.json'),'utf8'));
   results.longLongRanks={...record,oldObjectOwned:true,linkedLimitsAndMatrix:true,physicalRejections:true};
  }
  const wordPP=process.env.WORD_PREPROCESS_ARTIFACTS;
  if(wordPP){
   const {cases,replay:askWord}=preprocessingCases(wordPP);
   for(const x of cases)await askWord(x);
   const byName=new Map(cases.map(x=>[x.name,x]));
   const held=await askWord(byName.get('word'));
   await askWord(byName.get('word-edited'));
   await askWord(byName.get('word-undefined'));
   if(held.text!==fs.readFileSync(p.join(wordPP,'word','word.i'),'utf8'))
    throw Error('previously owned word.h output changed');
   for(const name of ['rescan','fresh','condition','word'])await askWord(byName.get(name));
   const longs=cases.filter(x=>x.name.startsWith('hex-l-'));
   const doubleLongs=cases.filter(x=>x.name.startsWith('hex-ll-'));
   results.wordPreprocess={fixtures:cases.length-longs.length-doubleLongs.length,rawHeaderTokens:874,reused:true,spellingLifecycle:true};
   if(doubleLongs.length)
    results.borrowedHexLongLong={fixtures:doubleLongs.length,physicalLocation:true,actualDefinitions:3};
   if(longs.length){
    const owned=await askWord(byName.get('hex-l-owned-initial'),true);
    const edited=await askWord(byName.get('hex-l-owned-edited'));
    const removed=await askWord(byName.get('hex-l-owned-removed'));
    await askWord(byName.get('hex-l-wide-codegen'));
    const restored=await askWord(byName.get('hex-l-owned-restored'));
    const kept=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
    const same=(a,b)=>Buffer.from(a.owned).equals(Buffer.from(b.owned));
    if(owned.text===edited.text||owned.text===removed.text||owned.text!==restored.text||
       same(owned,edited)||same(owned,removed)||!same(owned,restored)||
       !Buffer.from(owned.owned).equals(kept))
     throw Error('borrowed number changed an earlier owned object or retained a stale binding');
    results.borrowedHexLong={fixtures:longs.length,reused:true,physicalLocation:true,oldObjectOwned:true};
   }
  }
  const pairedSplice=async(dir,keys)=>{
   const {cases,replay}=preprocessingCases(dir), byName=new Map(cases.map(x=>[x.name,x]));
   for(const x of cases)await replay(x);
   const initial=byName.get(keys[0]), reject=byName.get(keys[2]);
   if(!reject?.error)throw Error('missing rejected splice case: '+keys[2]);
   const held=await replay(initial,true);
   const edited=await replay(byName.get(keys[1]));
   await replay(reject);
   const restored=await replay(initial);
   const earlier=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   if(held.text===edited.text||held.text!==restored.text||
      Buffer.from(held.owned).equals(Buffer.from(edited.owned))||
      !Buffer.from(held.owned).equals(earlier)||
      !Buffer.from(held.owned).equals(Buffer.from(restored.owned)))
    throw Error('owned splice result changed after resident Worker reuse: '+dir);
   return cases.length;
  };
  const joined=process.env.CONDITIONAL_JOIN_ARTIFACTS;
  if(joined){
   const fixtures=await pairedSplice(joined,['crlf-neither','crlf-edited','crlf-later-invalid-number']);
   results.conditionalJoins={fixtures,physicalLocation:true,reused:true};
  }
  const joinedKeys=['crlf-object','crlf-edit','crlf-same-size-reject'];
  const formal=process.env.FORMAL_JOIN_ARTIFACTS;
  if(formal){
   const fixtures=await pairedSplice(formal,joinedKeys);
   results.formalJoins={fixtures,fixedSlots:8,physicalLocation:true,reused:true};
  }
  const body=process.env.BODY_JOIN_ARTIFACTS;
  if(body){
   const fixtures=await pairedSplice(body,joinedKeys);
   results.bodyJoins={fixtures,physicalLocation:true,reused:true};
  }
  const groups=process.env.GROUP_SOURCE_ARTIFACTS;
  let namedGroups=false, formatGroups=false;
  if(groups){
   const {cases,replay}=preprocessingCases(groups);
   for(const x of cases)await replay(x);
   const byName=new Map(cases.map(x=>[x.name,x]));
   const take=(name,hold=false)=>replay(byName.get(name),hold);
   const first=await take('owned-first',true);
   const edited=await take('owned-edit');
   const removed=await take('owned-removed');
   await take('owned-bad');
   await take('resident-quote-shadow');
   await take('resident-angle-select');
   const restored=await take('owned-restored');
   const kept=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
   const equal=(a,b)=>Buffer.from(a.owned).equals(Buffer.from(b.owned));
   if(first.text===edited.text||first.text===removed.text||first.text!==restored.text||
      equal(first,edited)||equal(first,removed)||!equal(first,restored)||
      !Buffer.from(first.owned).equals(kept))
    throw Error('closed-group source shadow or earlier owned result');
   const names=cases.filter(x=>x.name.startsWith('named-'));
   const formats=cases.filter(x=>x.name.startsWith('format-'));
   namedGroups=!!names.length;
   formatGroups=!!formats.length;
   results.borrowedLiteralGroups={fixtures:cases.length-names.length-formats.length,rawHeaderTokens:123,withProbes:130,
                                  reused:true,physicalLocation:true,oldObjectOwned:true};
   if(namedGroups){
    const saved=await take('named-owned-first',true);
    const edit=await take('named-owned-edit');
    const gone=await take('named-owned-removed');
    await take('named-owned-reject');
    const reset=await take('named-owned-restored');
    const copy=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
    if(saved.text===edit.text||saved.text===gone.text||saved.text!==reset.text||
       equal(saved,edit)||equal(saved,gone)||!equal(saved,reset)||!Buffer.from(saved.owned).equals(copy))
     throw Error('late limits retained stale leaves or lost earlier owned output');
    results.lateLimitsGroups={fixtures:names.length,rawForwardSpellings:6,scalarTokens:10,
                              base:true,posix:true,reused:true,oldObjectOwned:true};
   }
   if(formatGroups){
    const old=Buffer.from(await page.evaluate(()=>[...globalThis.heldObject]));
    const stockCase=byName.get('format-stock-all');
    const stock=await replay(stockCase,false,true);
    const edit=await take('format-stock-edited');
    const gone=await take('format-stock-removed');
    await take('format-stock-live-removed');
    const restored=await replay(stockCase);
    const held=await page.evaluate(()=>({text:globalThis.heldText,object:[...globalThis.heldObject]}));
    if(stock.text===edit.text||stock.text===gone.text||stock.text!==restored.text||
       stock.text!==held.text||!old.equals(Buffer.from(held.object)))
     throw Error('quoted-tail reuse lost a previous owned result or returned stale source');
    results.quotedTailFormats={fixtures:formats.length,headerTokens:216,withAll55Uses:326,
                              liveSlots:256,reused:true,oldTextAndObjectOwned:true};
   }
  }
  if(includeRootCases){
   const {cases,replay}=preprocessingCases(includeRootCases);
   const byName=new Map(cases.map(x=>[x.name,x]));
   const first=byName.get('owned-first');
   const pf=first.inputs.map(k=>[k,fs.readFileSync(p.join(includeRootCases,first.name,k),'utf8')]);
   const held=await req('unit.c',pf,undefined,{includeRoot:first.includeRoot,holdObject:true});
   if(held.kind!=='object')throw Error('missing owned Worker object');
   for(const x of cases)await replay(x);
   const kept=await page.evaluate(()=>[...globalThis.heldObject]);
   if(!Buffer.from(held.object).equals(Buffer.from(kept)))
    throw Error('resident include edits changed an earlier owned object');
   const firstTail=await replay(byName.get('tail-owned-initial'),true);
   const editedTail=await replay(byName.get('tail-owned-edited'));
   await replay(byName.get('tail-owned-bad'));
   const restoredTail=await replay(byName.get('tail-owned-restored'));
   const heldTail=await page.evaluate(()=>[...globalThis.heldObject]);
   if(!Buffer.from(firstTail.owned).equals(Buffer.from(heldTail))||
      !Buffer.from(firstTail.owned).equals(Buffer.from(restoredTail.owned))||
      Buffer.from(firstTail.owned).equals(Buffer.from(editedTail.owned)))
    throw Error('resident include tails did not preserve prior owned result');
   const malformed=await page.evaluate(async()=>{
    if(!crossOriginIsolated)throw Error('shared-view control needs an isolated origin');
    const base={root:'unit.c',files:[['unit.c','int stable(void){return 0;}\n']]};
    return [
     await call({...base,includeRoot:['inc']}),
     await call({...base,includeRoot:'a'.repeat(512)}),
     await call({...base,includeRoot:'inc',files:[[42,'int stable(void){return 0;}\n']]}),
     await call({...base,includeRoot:'inc',files:[['unit.c',new Uint8Array(new SharedArrayBuffer(16))]]}),
    ].map(r=>[r.kind,r.error]);
   });
   const expected=['bad user include directory','bad user include directory',
                   'configured source names must be strings','configured sources must be unshared'];
   if(JSON.stringify(malformed)!==JSON.stringify(expected.map(s=>['error','Error: '+s])))
    throw Error('bad configured provider metadata: '+JSON.stringify(malformed));
   const raw=await page.evaluate(async ({checkGroups,checkNames,checkFormats})=>{
    const {instance}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
    const e=instance.exports, buf=e.memory.buffer, mem=new Uint8Array(buf), enc=new TextEncoder();
    const str=p=>new TextDecoder().decode(mem.subarray(p,mem.indexOf(0,p)));
    const begin=()=>{
     const name=enc.encode('unit.c');
     mem.set(name,e.pp_root());return e.pp_begin(name.length);
    };
    const configure=s=>{const b=enc.encode(s);mem.set(b,e.pp_dst());return e.pp_set_user_include(b.length);};
    const feed=s=>{const b=enc.encode(s);mem.set(b,e.pp_dst());return e.pp_feed(b.length);};
    if(begin()!==1||feed('#include "a.h"\n#include "b.h"\n#include "a.h"\n')!==1||
       str(e.pp_needed())!=='a.h'||feed('')!==1||str(e.pp_needed())!=='b.h'||
       feed('')!==2||str(e.pp_needed())!=='a.h'||e.pp_deps()!==3)
     throw Error('old raw caller or cached requested name changed');
    if(begin()!==1||configure('-')!==0||e.pp_deps()!==0)throw Error('raw invalid directory');
    if(begin()!==1||configure('inc')!==1||feed('#include "x.h"\n')!==1||
       str(e.pp_needed())!=='x.h'||e.pp_deps()!==1)
     throw Error('raw configured first candidate');
    const room=e.pp_limit();
    e.pp_locate(0);
    if(e.pp_miss()!==1||str(e.pp_needed())!=='inc/x.h'||e.pp_deps()!==1||
       e.pp_limit()!==room||feed('')!==2||e.pp_deps()!==2||str(e.pp_dep(1))!=='inc/x.h')
     throw Error('raw absence confused with source bytes or location');
    if(begin()!==1||feed('#include <x.h>\n')!==0||
       str(e.pp_error())!=='only quoted project-local includes are supported'||e.memory.buffer!==buf)
     throw Error('raw reset or stable memory contract changed');
    if(begin()!==1||feed('#include "x.h" /**/ /* close */\n')!==1||
       str(e.pp_needed())!=='x.h'||e.pp_size()!==1||feed('')!==2||e.pp_size()!==1)
     throw Error('raw tail introduced an extra output or request');
    if(begin()!==1||feed('#include "x.h" /**/ extra\n')!==0||
       str(e.pp_needed())!=='unit.c'||e.pp_size()!==1||e.pp_deps()!==1)
     throw Error('raw invalid tail changed old failed prefix');
    if(checkGroups){
     const span=String.raw`(0x7fffffff + L'\0' + 7)`,cap=128*1024;
     const pad=' '.repeat(cap-2-span.length),root='#include "g.h"\n'+pad;
     const header='#define G '+span+'\n';
     if(begin()!==1||feed(root+'G')!==1||str(e.pp_needed())!=='g.h'||
        feed(header)!==2||e.pp_size()!==cap||e.pp_deps()!==2)
      throw Error('raw closed span must fit exactly once');
     e.pp_locate(cap-1);
     if(str(e.pp_file())!=='unit.c'||e.pp_line()!==2||e.pp_col()!==pad.length+1)
      throw Error('raw closed span source origin at output boundary');
     if(begin()!==1||feed(root+' G')!==1||feed(header)!==0||
        e.pp_size()!==cap-span.length+1||e.pp_line()!==2||e.pp_col()!==pad.length+2||
        str(e.pp_error())!=='expanded source exceeds 128 KiB'||e.memory.buffer!==buf)
      throw Error('raw closed-span overflow published a partial group or changed ownership');
    }
    if(checkNames){
     const cap=128*1024,written='(0x7fffffffffffffffL+0xE -1)';
     const header='#define N 0xE\n#define G (0x7fffffffffffffffL+N-1)\n';
     const pad=' '.repeat(cap-3-written.length),root='#include "g.h"\n'+pad;
     if(begin()!==1||feed(root+'G')!==1||feed(header)!==2||e.pp_size()!==cap||
        new TextDecoder().decode(mem.subarray(e.compiler_input()+cap-written.length,e.compiler_input()+cap))!==written)
      throw Error('late group lexical fence or dense limit');
     if(begin()!==1||feed(root+' G')!==1||feed(header)!==0||e.pp_size()!==cap||
        e.pp_line()!==2||e.pp_col()!==pad.length+2||str(e.pp_error())!=='expanded source exceeds 128 KiB'||
        e.pp_feed(0)!==0)
      throw Error('late group raw prefix must reject at the invocation, not become ready');
     if(begin()!==1||feed('#define N 7\n#define Q "abc"\n#define H (N+Q)\nH\n')!==0||
        e.pp_size()!==6||e.pp_line()!==4||e.pp_col()!==1||e.memory.buffer!==buf)
      throw Error('late group later unsupported leaf changed raw prefix or memory lifetime');
    }
    if(checkFormats){
     const cap=128*1024, first='"abcdefghijklm"', second='"nopqrstuvwxyz"', written=first+second;
     const pad=' '.repeat(cap-3-written.length), root='#include "q.h"\n'+pad;
     const head='#define X '+first+'\n#define PAIR X '+second+'\n';
     if(begin()!==1||feed(root+'PAIR')!==1||feed(head)!==2||e.pp_size()!==cap||
        new TextDecoder().decode(mem.subarray(e.compiler_input()+cap-written.length,e.compiler_input()+cap))!==written)
      throw Error('quoted tail does not reach the exact output cap');
     if(begin()!==1||feed(root+' PAIR')!==1||feed(head)!==0||e.pp_size()!==cap-second.length+1||
        new TextDecoder().decode(mem.subarray(e.compiler_input()+e.pp_size()-first.length,e.compiler_input()+e.pp_size()))!==first||
        e.pp_line()!==2||e.pp_col()!==pad.length+2||str(e.pp_error())!=='expanded source exceeds 128 KiB'||
        e.pp_feed(0)!==0||e.memory.buffer!==buf)
      throw Error('quoted-tail raw prefix must reject, not publish or invalidate memory');
    }
    return {oldCaller:true,missPreservedRaw:true,noGrowth:true,pages:buf.byteLength/65536,tailPrefix:true};
   },{checkGroups:!!groups,checkNames:namedGroups,checkFormats:formatGroups});
   if(raw.pages!==61)throw Error('configured Worker initial memory pages changed');
   results.includeRoots={fixtures:cases.length,configuredInputRejections:expected.length,
                        reused:true,priorOwned:true,raw};
  }
  const repeat=await req('main.c',sources);
  if(repeat.kind!=='object'||h(Buffer.from(repeat.object))!==results.before.sha)throw Error('stale preprocessor state');
  console.log(JSON.stringify({chrome:b.version(),moduleBytes:q['/cozaic.wasm'][1].length,
    moduleHash:h(q['/cozaic.wasm'][1]),requests,imports:ready.imports,results,diagnostics,repeat:true},null,2));
 } finally {if(b)await b.close();server.close();}
}
main().catch(e=>{console.error(e);process.exitCode=1});
