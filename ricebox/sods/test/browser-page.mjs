// Owner of Workers, never the guest execution thread.
async function launch({name,argv,rows,timeoutMs=5000},index){
  const worker=new Worker('/test/browser-worker.mjs',{type:'module',name:'sods-independent-'+index});
  return await new Promise(resolve=>{
    const state={name,index,writes:[]};
    let finished=false;
    function finish(outcome){
      if(finished)return;finished=true;clearTimeout(limit);worker.terminate();resolve({...state,...outcome});
    }
    const limit=setTimeout(()=>finish({kind:'unexpected-timeout'}),timeoutMs);
    worker.onerror=e=>{e.preventDefault();finish({kind:'worker-error',message:e.message})};
    worker.onmessage=async ({data:r})=>{
      if(finished)return;
      if(r.kind==='identity'){state.identity=r;return}
      if(r.kind==='imports'){state.imports=r.imports;return}
      if(r.kind==='write'){
        state.writes.push([r.fd,r.bytes]);
        if(name==='spin'){
          try{
            // Deadline is in a separate Node process and is armed only once
            // after actual Wasm transport, not worker creation or compilation.
            const reply=await fetch('/watchdog',{method:'POST',body:JSON.stringify({name,index,fd:r.fd,bytes:r.bytes})});
            if(!reply.ok)throw Error('watchdog '+reply.status);
            if(await reply.text()!=='terminate')throw Error('watchdog protocol');
            finish({kind:'watched-timeout'});
          }catch(e){finish({kind:'watchdog-error',message:String(e)})}
        }
        return;
      }
      finish(r);
    };
    worker.postMessage({name,argv,rows});
  });
}
if(typeof document!=='undefined'){
  (async()=>{
    const traces=[];
    const response=await fetch('/cases.json');if(!response.ok)throw Error('scenario list');
    for(const [i,scenario]of (await response.json()).entries())traces.push(await launch(scenario,i));
    // Only the physical test transport needs cross-origin isolated atomics.
    // The original-package browser check and normal Sods execution do not.
    const recipe=await (await fetch('/transport.json')).json();
    let bounded,fragments;
    if(recipe){
      if(!globalThis.crossOriginIsolated) throw Error('missing physical transport isolation');
      const {exercise}=await import('./transport-replay.mjs');
      const [cc,elf]=await Promise.all(['/translator.wasm','/elf/transport'].map(async p=>new Uint8Array(await (await fetch(p)).arrayBuffer())));
      const {exerciseFragments}=await import('./fragment-budget.mjs');
      fragments=await exerciseFragments();
      bounded=await exercise(()=>new Worker('/test/transport-port.mjs',{type:'module'}),cc,elf,recipe.old,recipe.fresh);
    }
    await fetch('/result',{method:'POST',body:JSON.stringify({userAgent:navigator.userAgent,traces,bounded,fragments})});
  })().catch(e=>fetch('/result',{method:'POST',body:JSON.stringify({error:String(e)})}));
}
