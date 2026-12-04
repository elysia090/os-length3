/* No filesystem capability: only explicitly supplied project file bytes. */
let e, mem;
const enc = new TextEncoder(), dec = new TextDecoder('utf-8', {fatal:true});
function str(p) { return p ? dec.decode(mem.subarray(p, mem.indexOf(0,p))) : ''; }
function failure(reason, file = str(e.pp_file())) {
  return {kind:'reject', diagnostic:{file:file || null, line:e.pp_line(), column:e.pp_col(), reason}};
}
function compile(root, files, locate, includeRoot, sysroot, targetProfile, tlsModel) {
  const dirs = [[includeRoot, 'pp_set_user_include'], [sysroot, 'pp_set_sysroot']];
  const configured=dirs.some(([path])=>path!==undefined);
  if(targetProfile!==undefined&&targetProfile!=='x86_64-linux-musl')throw Error('bad target profile');
  const sources = new Map();
  for (const [path, data] of files) {
    if (sources.has(path) || !ArrayBuffer.isView(data)) throw Error('invalid or duplicate supplied source');
    if(configured&&typeof path!=='string')throw Error('configured source names must be strings');
    if(configured&&!(data.buffer instanceof ArrayBuffer))throw Error('configured sources must be unshared');
    sources.set(path,new Uint8Array(data.buffer,data.byteOffset,data.byteLength));
  }
  const name=enc.encode(root);
  if (!name.length || name.length>=512) throw Error('bad root source name');
  mem.set(name,e.pp_root());
  let status=targetProfile===undefined?e.pp_begin(name.length):e.pp_begin_hosted(name.length,locate?0:1);
  for(const [path,set] of dirs) {
    if(path===undefined||status!==1)continue;
    if(typeof path!=='string'||!path.length||path.length>=512)
      throw Error(set==='pp_set_user_include'?'bad user include directory':'bad sysroot directory');
    const bytes=enc.encode(path);
    if(bytes.length>=512)
      throw Error(set==='pp_set_user_include'?'bad user include directory':'bad sysroot directory');
    mem.set(bytes,e.pp_dst());
    if(!e[set](bytes.length))return failure(str(e.pp_error()));
  }
  while(status===1) {
    const name=str(e.pp_needed()), src=sources.get(name);
    if(!src) {
      if(!configured||!e.pp_deps())return failure('missing supplied file: '+name);
      status=e.pp_miss();continue;
    }
    // At PP_FILES the core offered a presence-only local quote probe.
    if(configured&&e.pp_deps()===64)return failure('too many included files');
    if(src.length>e.pp_limit())return failure('source capacity exceeded: '+name);
    mem.set(src,e.pp_dst());
    status=e.pp_feed(src.length);
  }
  if(status!==2)return failure(str(e.pp_error()));
  const deps=[];
  for(let i=0;i<e.pp_deps();i++)deps.push(str(e.pp_dep(i)));
  if(locate){
    const o=e.compiler_input(), n=e.pp_size();
    const text=dec.decode(mem.subarray(o,o+n));
    const locations=locate.map(at=>{
      if(!Number.isInteger(at)||at<0||at>=n)throw Error('bad expanded offset');
      e.pp_locate(at);
      return {file:str(e.pp_file()),line:e.pp_line(),column:e.pp_col()};
    });
    return {kind:'preprocessed',text,dependencies:deps,locations};
  }
  if(tlsModel!==undefined||e.compiler_set_tls_model){
    const models=['global-dynamic','local-dynamic','initial-exec','local-exec'];
    if(!e.compiler_set_tls_model?.(models.indexOf(tlsModel??models[0])))throw Error('bad TLS model');
  }
  const n=(targetProfile===undefined?e.compiler_run:e.compiler_run_hosted)(e.pp_size());
  if(!n) {
    e.pp_locate(e.compiler_error_at());
    return failure(str(e.compiler_error()));
  }
  const o=e.compiler_output();
  return {kind:'object', object:mem.slice(o,o+n),dependencies:deps};
}
self.onmessage=async({data})=>{
  try {
    if(!e){
      const {instance,module}=await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm'));
      const imports=WebAssembly.Module.imports(module);
      if(imports.length)throw Error('compiler host unexpectedly imports a dependency');
      e=instance.exports; mem=new Uint8Array(e.memory.buffer);
      return postMessage({kind:'ready',imports});
    }
    const result=compile(data.root,data.files,data.locate,data.includeRoot,data.sysroot,data.targetProfile,data.tlsModel);
    postMessage(result,result.object?[result.object.buffer]:[]);
  }catch(err){postMessage({kind:'error',error:String(err)});}
};
