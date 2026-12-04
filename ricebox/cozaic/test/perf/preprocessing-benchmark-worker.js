const enc=new TextEncoder(), name=enc.encode('unit.c');
const decoder=new TextDecoder();
let compiler,memory,source,owned;
function string(at){return decoder.decode(memory.subarray(at,memory.indexOf(0,at)));}
self.onmessage=async({data})=>{
 try{
  if (data.wasm) {
   const module=await WebAssembly.instantiateStreaming(fetch(data.wasm));
   compiler=module.instance.exports;
   memory=new Uint8Array(compiler.memory.buffer);
   return postMessage({ready:true});
  }
  if (data.source) {
   source=new Uint8Array(data.source);
   owned=new Uint8Array(131072);
   return postMessage({ready:true});
  }
  const c=compiler;
  let size;
  const start=performance.now();
  for(let i=0;i<data.count;i++){
   memory.set(name,c.pp_root());
   if(c.pp_begin(name.length)!==1||(data.mode&&!c.pp_set_target()))throw Error(string(c.pp_error()));
   memory.set(source,c.pp_dst());
   if(c.pp_feed(source.length)!==2)throw Error(string(c.pp_error()));
   size=c.pp_size();
   const first=c.compiler_input();
   owned.set(memory.subarray(first,first+size));
  }
  const us=1000*(performance.now()-start)/data.count;
  let digest=2166136261;
  for(let i=0;i<size;i++)digest=Math.imul(digest^owned[i],16777619)>>>0;
  postMessage({us,size,digest});
 }catch(err){postMessage({error:String(err)});}
};
