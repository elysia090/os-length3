// Shared public-entry driver: every emitted byte comes from the guest's OUT.
// Sample bytes are supplied by independently chosen physical media / RX wire.
export async function serialRun(make,f,media,input,{budget=4096,clock=false}={}){
  const frame=32,cell=frame*4096,wire=[],requests=[];
  const m=make({frames:f.ram.length/4096,physicalBits:39,ram:f.ram.subarray(0,cell),
    entry:f.syms._start,serial:true,legacyClock:clock,pageSource:{first:frame,count:1}});
  let rx=false;
  for(let i=0;i<128;i++){
    const r=await m.run({maxUnits:budget});
    if(r.status==='budget')continue;
    if(r.status==='halt')return {m,r,wire,requests};
    if(r.status!=='device')throw Error('guest stopped: '+r.status);
    const t=r.request;requests.push(t);
    if(t.kind==='physical-page'){
      if(t.frame!==frame||!m.devices.reply(structuredClone(t),media))throw Error('invalid page request');
    }else if(t.kind==='uart-tx'){
      wire.push(t.byte);
      if(!rx){
        const credit=m.devices.receiveCredit();
        if(!credit||!m.devices.reply(structuredClone(credit),input))throw Error('RX not accepted');
        rx=true;
      }
      if(!m.devices.reply(structuredClone(t),true))throw Error('TX not accepted');
    }else throw Error('unknown device request');
  }
  throw Error('guest did not halt');
}
