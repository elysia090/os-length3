import type {DirectoryExports} from './abi.ts';
import type {Bytes} from './contracts.ts';

export type PreparationProfile = 'SDLEARN1' | 'S20JQ001' | 'S20JQ002';
export type DirectoryFactory = () => DirectoryExports;
type ModuleProducer = (bytes: Bytes) => Promise<WebAssembly.Module>;
interface PreparedModule { module: WebAssembly.Module; id: number }
interface Plan {
  id: number; receipt: Uint8Array; code: number;
  module: WebAssembly.Module | undefined; promise: Promise<PreparedModule>;
}
interface Rule { key: string; bytes: Uint8Array; id: number }
interface CatalogCut { bytes: Bytes; total: number; version: bigint }
interface CatalogReply { bytes: Bytes | Uint8Array; total: number; accepted?(): void }
type CatalogIndex = () => DirectoryExports | undefined;
export type LearningCache = ReturnType<typeof learningCache>;
// Direct recipes implement only these three methods. Shared Images also
// supply the directory reader used to consume actual catalog observations.
export type PreparationCache = Pick<LearningCache, 'compile' | 'module' | 'refused'>
  & Partial<Pick<LearningCache, 'owner' | 'rememberEntries'>>;

/** Image-private exact content and entry directory. No owner authority is shared. */
const encoder=new TextEncoder(),ruleFrame=encoder.encode('SDLEARN1');
// Directory event frames keep their old header; plans and contained instruction
// records select a known vocabulary, never a caller-declared string.
export function preparationProfile(contract: number | undefined): PreparationProfile | undefined{
 if(contract===1)return 'SDLEARN1';
 if(contract===0x20145101)return 'S20JQ001';
 if(contract===0x20145102)return 'S20JQ002';
}
const LIMIT=4096,RULE_LIMIT=65536,PLAN_LIMIT=1024,BYTE_LIMIT=16*1024*1024;
// The enclosing Image fixes the engine profile, CPU mode, source and load bias.
// Rust encodes every instruction field and exact source bytes in this key.
function exact(bytes: Uint8Array) {
 // A code unit per byte, including zero and invalid UTF-8. Bound the argument
 // list even for receipts too large to retain.
 if(bytes.length<=LIMIT)return (String.fromCharCode.apply as (receiver: null, args: ArrayLike<number>) => string)(null,bytes);
 let key='';
 for(let at=0;at<bytes.length;at+=LIMIT)
  key+=(String.fromCharCode.apply as (receiver: null, args: ArrayLike<number>) => string)(null,bytes.subarray(at,at+LIMIT));
 return key;
}
function header(bytes: Uint8Array,kind: number,profile: Uint8Array){
 if(!(bytes instanceof Uint8Array)||bytes.length<9||bytes[8]!==kind||profile.some((b,i)=>bytes[i]!==b))
  throw Error('private catalog profile');
}
// The Rust index is a separate, import-free metadata store; it has no access to
// guest code, guest RAM, executable slots, or any owner's JavaScript objects.
function sectionReply(index: DirectoryExports, key: number, base: bigint | undefined): CatalogCut {
 const length=index.envelope(key,base===undefined?0:1,base??0n)>>>0;
 if(length<31||length>4096)throw Error('invalid private index cut');
 // Copy synchronously. Following a mutable MRU link after yielding could skip
 // a key moved to the front. Shared memory is never exposed to a reader.
 const bytes=new Uint8Array(index.memory.buffer,index.reply_pointer()>>>0,length).slice();
 return {bytes,total:length,version:new DataView(bytes.buffer).getBigUint64(20,true)};
}
let nextImage=0n;
const nextTag=(n: bigint)=>{if(n===0xffffffffffffffffn)throw RangeError('catalog identity exhausted');return n+1n;};
function readerFor(index: CatalogIndex,chunk: (id: number) => Bytes | undefined,plan: (id: number) => Plan | undefined,imageTag: bigint,readerTag: bigint,isSoleFirst: () => boolean) {
 const cursors=new Map<number, bigint>(), staged=new Map<number, CatalogCut>();
 let clock=0n,closed=false;
 const live=()=>{if(closed)throw Error('catalog owner retired');};
 return Object.freeze({
  imageTag,readerTag,isSoleFirst,
  updates(invalidate: (section: number, slot: number) => void) {
   live();
   const shared=index()!,now=shared.version();
   if(clock===now)return;
   // No guest callback occurs while walking the mutable recency links. First
   // freeze the cuts, then notify this reader. A reentrant later write belongs
   // to the next tick rather than silently moving a node under this iterator.
   const dirty=new Map<number, CatalogCut>();
   function changed(key: number) {
    const base=cursors.get(key);
    if(base===undefined||dirty.has(key))return;
    const version=shared.section_version(key);
    if(base===version||staged.get(key)?.version===version)return;
    dirty.set(key,sectionReply(shared,key,base));
   }
   // Race two complete scans. Counting writes is not a valid size estimate:
   // a million rewrites of one section still change just one section. When
   // either iterator finishes it covers every possible local intersection.
   const local=cursors.keys();
   let key=shared.newest_section()>>>0;
   while(key!==0xffffffff&&shared.section_version(key)>clock){
    const next=local.next();if(next.done)break;
    changed(next.value);
    if(cursors.has(key))changed(key);
    key=shared.older_section(key)>>>0;
   }
   for(const [key,cut] of dirty) {
    if(cut.bytes[28]===1) {
     // Missing an old deletion: refresh this section, never all sections.
     for(let i=0;i<256;i++)invalidate(key,i);
    } else for(let p=31;p<cut.total;p+=13)invalidate(key,cut.bytes[p]);
    staged.set(key,cut);
   }
   clock=now;
  },
  request(kind: number,id: number,offset: number): CatalogReply {
   live();
   if(kind===1){
    const shared=index()!,base=cursors.get(id),cached=staged.get(id);
    const cut=cached?.version===shared.section_version(id)?cached!:sectionReply(shared,id,base);
    return {...cut,accepted(){live();cursors.set(id,cut.version);staged.delete(id);}};
   }
   if(kind===2){const bytes=chunk(id);if(!bytes)throw Error('unknown rule chunk');return{bytes,total:bytes.length};}
   if(kind===3){
    const p=plan(id);if(!p?.module)return{bytes:new Uint8Array(0),total:0};
    if(offset>p.receipt.length)throw Error('plan cursor');
    return{bytes:p.receipt.subarray(offset,offset+LIMIT),total:p.receipt.length};
   }
   throw Error('unknown catalog request');
  },
  release(){closed=true;cursors.clear();staged.clear();}
 });
}
const directoryModules=new WeakMap<WebAssembly.Module, WebAssembly.Module>();
export function directoryFactory(module: WebAssembly.Module): DirectoryFactory;
export function directoryFactory(module: WebAssembly.Module, optional: true): CatalogIndex;
export function directoryFactory(module: WebAssembly.Module, optional=false) {
  // A reader disappears with its owner. The only Image-wide mutable Rust
  // instance is an import-free metadata map, not a spare guest CPU or RAM.
  let directoryModule: WebAssembly.Module | undefined;
  function makeDirectory(){
    if(!directoryModule){
      directoryModule=directoryModules.get(module);
      if(!directoryModule){
        const sections=WebAssembly.Module.customSections(module,'sods.directory');
        if (optional && !sections.length) return;
        if(sections.length!==1)throw Error('compiler needs one directory index');
        directoryModule=new WebAssembly.Module(sections[0]);
        directoryModules.set(module,directoryModule);
      }
    }
    return new WebAssembly.Instance(directoryModule).exports as DirectoryExports;
  }
  return makeDirectory;
}

/** The native VM owns Module handles; exact byte equality and bounded
 * reservations are private to this Image's Rust directory. A Module is not
 * an owner binding. No byte view from an owner survives a synchronous call. */
function nativeModules(directory: CatalogIndex, recycle=false) {
  const jobs = new Map<number, Promise<WebAssembly.Module>>();
  // An Image keeps stable ids. A private recipe holds the actual Module
  // independently, so its exact-byte lookup can expire in FIFO order.
  const recent = recycle ? new Int32Array(512) : undefined;
  let cursor = 0;
  function stage(bytes: Bytes) {
    const d=directory();
    if(typeof d?.module_input!=='function')return;
    const p=d.module_input(bytes.length)>>>0;
    if(!p)return;
    new Uint8Array(d.memory.buffer,p,bytes.length).set(bytes);
    return d;
  }
  return {
    same(id: number,bytes: Bytes){return Boolean(stage(bytes)?.module_same(id));},
    reserve(bytes: Bytes,retain: boolean){return stage(bytes)?.module_reserve(Number(retain))??0;},
    compile(id: number,bytes: Bytes,produce: ModuleProducer){
      if(!id)return produce(bytes);
      const found=jobs.get(id);
      if(found)return found;
      // Publish the promise before invoking a producer. Cancellation of any
      // one owner is independent of this immutable image-level computation.
      if (recent && id > 0) {
        const old = recent[cursor]!;
        if (old) {
          jobs.delete(old);
          directory()!.module_release(old);
        }
        recent[cursor] = id;
        cursor = (cursor + 1) % recent.length;
      }
      const job=Promise.withResolvers<WebAssembly.Module>();
      jobs.set(id,job.promise);
      const remove=()=>{jobs.delete(id);directory()!.module_release(id);};
      const failed=(e: unknown)=>{remove();job.reject(e);};
      try{
        Promise.resolve(produce(bytes)).then(m=>{
          if(id<0)remove();
          job.resolve(m);
        },failed);
      }catch(error){failed(error);}
      return job.promise;
    }
  };
}

// A sole caller waits here. Keep completed immutable code in this
// owner's directory, with no retained guest permissions or slot numbers.
export function localModules(module: WebAssembly.Module) {
  const index = directoryFactory(module, true)();
  const cache = nativeModules(() => index, true);
  return (bytes: Bytes, produce: ModuleProducer) =>
    cache.compile(cache.reserve(bytes, true), bytes, produce);
}

// One Direct runner can reuse native jobs for byte-identical emissions.
// Every launch still owns a separate recipe map, including its artifact
// numbers and retention limits. A launch without a request opens neither.
export function directRecipes(makeDirectory: DirectoryFactory): () => PreparationCache {
  let directory: DirectoryExports | undefined;
  let jobs: ReturnType<typeof nativeModules> | undefined;
  return () => {
    let cache: PreparationCache | undefined;
    const get = () => cache ??= learningCache(makeDirectory, 'S20JQ002',
      jobs ??= nativeModules(() => directory ??= makeDirectory(), true));
    return {
      compile(...args) { return get().compile(...args); },
      module(id) { return get().module(id); },
      refused() { get().refused(); }
    };
  };
}

export function learningCache(makeDirectory?: DirectoryFactory,planHeader: PreparationProfile='SDLEARN1',
  jobs?: ReturnType<typeof nativeModules>){
 const profile=encoder.encode(planHeader);
 const chunks=new Map<number, Bytes>(),byRule=new Map<string, {rule: number; chunk: number}>(),byRecipe=new Map<string, Plan>(),byId=new Map<number, Plan>();
 let nextChunk=1,nextRule=1,nextPlan=1,retained=0,shared: DirectoryExports | undefined;
 const imageTag=nextImage=nextTag(nextImage);let nextReader=0n;
 const index=()=>shared??=makeDirectory?.();
 const native=jobs??nativeModules(index);
 const stats={rules:0,chunks:0,plans:0,bytes:0,rejectedRules:0,rejectedPlans:0,importRefusals:0};
 function publishRules(rows: Rule[]){
  if(rows.length===0)return;
  const size=13+rows.reduce((n,r)=>n+8+r.bytes.length,0);
  if(size>LIMIT||rows.length>256)throw Error('rule chunk bound');
  if(nextChunk>0xffffffff||retained+size>BYTE_LIMIT){stats.rejectedRules+=rows.length;return;}
  const chunk=nextChunk++,bytes=new Uint8Array(size),v=new DataView(bytes.buffer);
  bytes.set(ruleFrame);bytes[8]=4;v.setUint32(9,rows.length,true);let at=13;
  for(const row of rows){
   v.setUint32(at,row.id,true);v.setUint32(at+4,row.bytes.length,true);at+=8;
   bytes.set(row.bytes,at);at+=row.bytes.length;
   byRule.set(row.key,Object.freeze({rule:row.id,chunk}));
  }
  chunks.set(chunk,bytes);retained+=size;stats.rules=byRule.size;stats.chunks++;stats.bytes=retained;
 }
 return Object.freeze({
  rememberEntries(batch: Uint8Array){
   if(batch.length===0)return;header(batch,3,ruleFrame);
   if(batch.length>LIMIT||batch.length<13)throw Error('bounded learning event');
   const view=new DataView(batch.buffer,batch.byteOffset,batch.byteLength),count=view.getUint32(9,true);
   const observations=new Map<number, string>(),newRules=new Map<string, Rule>();let at=13;
   for(let i=0;i<count;i++){
    if(at+8>batch.length)throw Error('truncated event');
    const pc=view.getUint32(at,true),n=view.getUint32(at+4,true);at+=8;
    if(n>batch.length-at)throw Error('truncated content');
    const bytes=batch.subarray(at,at+n);at+=n;const key=exact(bytes);
    observations.set(pc,key);
    if(!byRule.has(key)&&!newRules.has(key)){
     if(nextRule>RULE_LIMIT||n+21>LIMIT){stats.rejectedRules++;continue;}
     newRules.set(key,{key,bytes,id:nextRule++});
    }
   }
   if(at!==batch.length)throw Error('trailing event');
   let rows: Rule[]=[],size=13;
   for(const row of newRules.values()){
    if(size+8+row.bytes.length>LIMIT||rows.length===256){publishRules(rows);rows=[];size=13;}
    rows.push(row);size+=8+row.bytes.length;
   }
   publishRules(rows);
   for(const [pc,key] of observations){
    const c=byRule.get(key);if(c&&index()!.observe(pc,c.rule,c.chunk)!==1)stats.rejectedRules++;
   }
  },
  owner(){
   const reader=nextReader=nextTag(nextReader);
   // Readers can publish before their peers return from an await. A later
   // release must never restore the first reader's exclusive status.
   const pristine=reader===1n&&!shared&&!byRule.size&&!byRecipe.size;
   return readerFor(index,id=>chunks.get(id),id=>byId.get(id),imageTag,reader,
     ()=>pristine&&nextReader===reader);
  },
  async compile(receipt: Uint8Array,bytes: Bytes,produce: ModuleProducer,relativeEntry?: number): Promise<PreparedModule>{
   header(receipt,1,profile);
   if(relativeEntry!==undefined&&(!Number.isInteger(relativeEntry)||relativeEntry<0||relativeEntry>0xffffffff))
    throw Error('entry association');
   // A standalone immutable preparation has no entry association. With an
   // address, only the still-current actual observation can select this plan.
   const observed=relativeEntry===undefined?0n:index()!.stamp(relativeEntry);
   const associate=(ready: PreparedModule)=>{if(ready.id&&observed!==0n)index()!.associate(relativeEntry!,observed,ready.id);return ready;};
   const key=exact(receipt),found=byRecipe.get(key);
   // A receipt names an owner-checked entry. On a fresh emission, never infer
   // equivalent native code merely from that receipt or a hash.
   if(found&&native.same(found.code,bytes))return found.promise.then(associate);
   const charge=receipt.length+bytes.length;
   const canRetain=!found&&receipt.length<=65536&&byRecipe.size<PLAN_LIMIT
     &&nextPlan<=0xffffffff&&retained+charge<=BYTE_LIMIT;
   const code=native.reserve(bytes,canRetain);
   if(!canRetain||code<=0){
    stats.rejectedPlans++;
    return {module:await native.compile(code,bytes,produce), id:0};
   }
   const shared=Promise.withResolvers<PreparedModule>();
   const entry: Plan={id:nextPlan++,receipt:receipt.slice(),code,module:undefined,promise:shared.promise};
   byRecipe.set(key,entry);byId.set(entry.id,entry);retained+=charge;stats.bytes=retained;
   native.compile(code,bytes,produce).then(module=>{
    entry.module=module;stats.plans++;
    shared.resolve({module,id:entry.id});
   },error=>{
    byRecipe.delete(key);byId.delete(entry.id);retained-=charge;stats.bytes=retained;
    shared.reject(error);
   });
   return shared.promise.then(associate);
  },
  module(id: number){const p=byId.get(id);if(!p?.module)throw Error('missing private compiled artifact');return p.module;},
  refused(){stats.importRefusals++;},
  stats(){return{...stats,entries:shared?.stat(0)??0,directories:shared?.stat(1)??0};}
 });
}
