// Observe the real OS/CPU handoff. Do not supply syscall results or execute
// handlers here: all dispatch, waiting and register changes belong to TSLinux.
export function processAbiObservation(mark) {
  const calls=[],watched=new Set([0,1,2,3,9,11,13,14,15,17,33,62,72,127,131,200,234,257,271]);
  function follow(s) {
    if(s.kind==='exit')return s;
    const nr=s.kind==='syscall'?Number(s.number):null;
    if(nr!==null)mark?.(nr);else if(s.kind==='timeslice')mark?.('timeslice');
    const row=watched.has(nr)&&calls.length<256?{number:nr,args:s.args.map(String)}:null;
    if(row)calls.push(row);
    const next=value=>value?.then?value.then(follow):follow(value);
    function result(value) {if(row&&typeof value==='bigint')row.result=String(BigInt.asIntN(64,value));}
    return Object.freeze({...s,
      resume(...args){if(nr!==null)result(args[0]);return next(s.resume(...args));},
      ...('context' in s?{context(...args){if(nr!==null)result(args[0]);return s.context(...args);}}:{}),
      ...('enter' in s?{enter(ctx){if(row)row.transferred=true;return next(s.enter(ctx));}}:{}),
    });
  }
  return {calls,observe:cpu=>(space,opts)=>follow(cpu(space,opts))};
}
