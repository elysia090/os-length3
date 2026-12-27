// Independent x86 witnesses for the region compiler. The assembler and
// Linux oracle live in the caller; this module is also a real browser Worker.
const end='mov $37,%edi; mov $60,%eax; syscall; ud2';
const write=name=>'mov $1,%eax; mov $1,%edi; lea '+name+'(%rip),%rsi; mov $5,%edx; syscall';
const words='\n.data\narmed:.ascii "ARM!\\n"\ndone:.ascii "DONE\\n"';
export const functions=64;
const calls=5000;
// No two functions share code, and the guest checks what they computed.
const operation=i=>[['add','xor','sub'][i%3],(i+1)*65537+13*(i+37)**2];
const start=0x1122334455667788n;
let sum=start;
for(let i=0;i<functions;i++){
  const [op,n]=operation(i);
  for(let k=0;k<calls;k++)sum=BigInt.asUintN(64,op==='add'?sum+BigInt(n):op==='xor'?sum^BigInt(n):sum-BigInt(n));
}
const word=n=>'0x'+n.toString(16);
const each=body=>Array.from({length:functions},(_,i)=>body(i)).join('\n');
// Each function is called often enough to earn a translation, one after
// another. The first write comes halfway, so a Stop has some before it and
// has to arrive before the rest.
export const budgetGuest='movabs $'+word(start)+',%r8\n'+
  each(i=>(i===functions/2?write('armed')+'; ':'')+'mov $'+calls+',%ebx\nl'+i+': lea f'+i+'(%rip),%r13; call *%r13; dec %ebx; jnz l'+i)+
  '\nmovabs $'+word(sum)+',%r9; cmp %r9,%r8; jne bad; '+write('done')+'; '+end+'\nbad: ud2\n'+
  each(i=>'f'+i+': '+operation(i)[0]+' $'+operation(i)[1]+',%r8; ret')+words;
export const largeGuest='mov $200,%ebx\nagain: lea first(%rip),%r13; call *%r13; dec %ebx; jnz again; '+end+
  '\nfirst: xor %r8,%r8\n'+'add $13,%r8\n'.repeat(767)+'cmp $9971,%r8; jne bad; ret\nbad: ud2';

if(typeof DedicatedWorkerGlobalScope!=='undefined' && self instanceof DedicatedWorkerGlobalScope) {
  self.onmessage=async({data:{name,control}})=>{
    try{
      const {open,run}=await import('../src/index.mjs');
      const read=async url=>{const r=await fetch(url);if(!r.ok)throw Error('missing '+url);return new Uint8Array(await r.arrayBuffer());};
      const [cc,elf]=await Promise.all([read('/translator.wasm'),read('/elf/'+name)]);
      const image=(await open(cc))(elf);
      await image.module(); // only count region compiles below, not root setup
      const sizes=[],writes=[];
      if(name==='large') {
        WebAssembly.Module=new Proxy(WebAssembly.Module,{construct(target,args){
          if(args[0] instanceof Uint8Array)sizes.push(args[0].byteLength);
          return Reflect.construct(target,args);
        }});
      }
      let armed;
      const status=await run(image,(fd,bytes)=>{
        writes.push([fd,[...bytes]]);
        if(control && armed===undefined){
          armed=image.work.requests;
          // This port already contains the owner's Stop. Start delivery only
          // after a real guest write; no timer, mock compile or sleeping poll.
          control.onmessage=({data})=>{
            if(data!=='stop')throw Error('unexpected control');
            self.postMessage({kind:'stop',armed,observed:image.work.requests,writes});
            control.close();self.close();
          };
        }
        return bytes.length;
      });
      self.postMessage({kind:'exit',status,work:image.work,sizes,writes});
    }catch(e){self.postMessage({kind:'error',message:String(e)});}
  };
}

export async function exerciseFragments(){
  async function once(name,stop){
    const worker=new Worker('/test/fragment-budget.mjs',{type:'module'});
    const channel=stop?new MessageChannel():null;
    try{
      const result=new Promise((resolve,reject)=>{worker.onmessage=e=>resolve(e.data);worker.onerror=reject;});
      if(channel)channel.port1.postMessage('stop'); // pending before the Worker can run
      worker.postMessage({name,control:channel?.port2},channel?[channel.port2]:[]);
      return await result;
    }finally{worker.terminate();channel?.port1.close();}
  }
  const stopped=await once('burst',true);
  const restarted=await once('burst',false);
  const large=await once('large',false);
  return {stopped,restarted,large};
}
