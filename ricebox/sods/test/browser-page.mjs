// Owner of Workers, never the guest execution thread.
async function launch(name,index){
  const worker=new Worker('/test/browser-worker.mjs',{type:'module',name:'sods-independent-'+index});
  return await new Promise(resolve=>{
    const state={name,index,writes:[]};
    let finished=false;
    function finish(outcome){
      if(finished)return;finished=true;clearTimeout(limit);worker.terminate();resolve({...state,...outcome});
    }
    const limit=setTimeout(()=>finish({kind:'unexpected-timeout'}),5000);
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
    worker.postMessage({name});
  });
}
if(typeof document!=='undefined'){
  (async()=>{
    const traces=[];
    for(const [i,name]of ['stdio','illegal','noread','header','spin','stdio'].entries())traces.push(await launch(name,i));
    await fetch('/result',{method:'POST',body:JSON.stringify({userAgent:navigator.userAgent,traces})});
  })().catch(e=>fetch('/result',{method:'POST',body:JSON.stringify({error:String(e)})}));
}
