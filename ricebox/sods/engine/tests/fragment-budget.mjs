// Independent x86 witnesses for the cold fragment compiler. The assembler and
// Linux oracle live in the caller; this module is also a real browser Worker.
const end='mov $37,%edi; mov $60,%eax; syscall; ud2';
const entry='lea first(%rip),%r13; call *%r13; ud2\nfirst:';
const write=name=>'mov $1,%eax; mov $1,%edi; lea '+name+'(%rip),%rsi; mov $5,%edx; syscall';
export const budgetGuest=entry+write('armed')+'; jmp b0\n'+
  Array.from({length:256},(_,i)=>'b'+i+': inc %r8; jmp b'+(i+1)).join('\n')+
  '\nb256: '+write('done')+'; '+end+'\n.data\narmed:.ascii "ARM!\\n"\ndone:.ascii "DONE\\n"';
// Every cold block below has the same shape but a different destination.
// A ready template must still yield to a Stop message before the final write.
export const shapeBudgetGuest=entry+write('armed')+'; jmp s0\n'+
  Array.from({length:1024},(_,i)=>'s'+i+': jmp s'+(i+1)).join('\n')+
  '\ns1024: '+write('done')+'; '+end+'\n.data\narmed:.ascii "ARM!\\n"\ndone:.ascii "DONE\\n"';
export const largeGuest=entry+'xor %r8,%r8\n'+'add $13,%r8\n'.repeat(767)+
  'cmp $9971,%r8; jne bad; '+end+'\nbad: ud2';

// Native-compile pressure is separate from the equal-byte placement fixture.
// Each immediate changes the live accumulator; the ELF writes the actual result.
export const distinctBlockCount=96;
const distinctInitial=0x1122334455667788n;
const distinctOperations=Array.from({length:distinctBlockCount},(_,i)=>[
  ['add','xor','sub'][i%3], (i+1)*65537+13*(i+37)**2
]);
const distinctChecksum=distinctOperations.reduce((value,[op,imm])=>{
  const n=BigInt(imm);
  return BigInt.asUintN(64,op==='add'?value+n:op==='xor'?value^n:value-n);
},distinctInitial);
export const distinctExpected=Array.from({length:8},(_,i)=>Number((distinctChecksum>>BigInt(i*8))&255n));
export const distinctBudgetGuest=
  'lea firstDistinct(%rip),%r13; call *%r13; mov $99,%edi; mov $60,%eax; syscall\n'+
  'firstDistinct: movabs $0x'+distinctInitial.toString(16)+',%r8; jmp d0\n'+
  distinctOperations.map(([op,n],i)=>'d'+i+': '+op+' $'+n+',%r8; jmp d'+(i+1)).join('\n')+
  '\nd'+distinctBlockCount+': mov %r8,checksum(%rip); mov $1,%eax; mov $1,%edi; '+
  'lea checksum(%rip),%rsi; mov $8,%edx; syscall; mov $37,%edi; mov $60,%eax; syscall\n'+
  '.data\nchecksum:.quad 0';

if(typeof DedicatedWorkerGlobalScope!=='undefined' && self instanceof DedicatedWorkerGlobalScope) {
  self.onmessage=async({data:{name,control}})=>{
    try{
      const {open,run}=await import('../../src/index.mjs');
      const read=async url=>{const r=await fetch(url);if(!r.ok)throw Error('missing '+url);return new Uint8Array(await r.arrayBuffer());};
      const [cc,elf]=await Promise.all([read('/translator.wasm'),read('/elf/'+name)]);
      const image=(await open(cc))(elf);
      await image.module(); // only count fragment compiles below, not root setup
      const sizes=[],writes=[];
      if(name==='large') {
        const compile=WebAssembly.compile;
        WebAssembly.compile=function(bytes){sizes.push(bytes.byteLength);return compile.call(this,bytes);};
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
  const shapeStop=await once('shapes',true);
  const shapeRestart=await once('shapes',false);
  const distinct=await once('distinct',false);
  return {stopped,restarted,large,shapeStop,shapeRestart,distinct};
}
