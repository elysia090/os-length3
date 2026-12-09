// All instance/table bindings belong to this one live CPU. When an unrelated
// mapping changes, keep the exact same Wasm functions and slots for still-live
// grants. Never retain an entry just because its PC is reused again.
const LIMIT=32768;
export function taskLinks(core,space,work) {
  const entries=new Set(),free=[],index=new DataView(core.index.buffer);
  let highest=0,epoch=space.generation;
  const stable=()=>{if(space.generation!==epoch)throw Error('mapped code changed during execution');};
  function publish(row){
    const at=core.probe(Number(row.pc));row.at=at;
    index.setUint32(at,Number(row.pc),true);index.setUint32(at+4,row.slot,true);
  }
  function refresh(){
    const current=space.generation;if(current===epoch)return;
    const retired=[];
    for(const row of entries)if(space.find(row.pc,current)!==row.grant)retired.push(row);
    if(space.generation!==current)throw Error('mapped code changed during execution');
    ++work.generations;work.retained+=entries.size-retired.length;
    if(retired.length){
      // Open-addressed collisions require rebuilding the surviving index.
      // Clear only occupied buckets, not the whole 512 KiB index, and leave
      // every surviving module, instance and function-table slot alone.
      for(const row of entries){index.setUint32(row.at,0,true);index.setUint32(row.at+4,0,true);}
      for(const row of retired){core.table.set(row.slot,null);entries.delete(row);free.push(row.slot);}
      work.retired+=retired.length;
      for(const row of entries)publish(row);
    }
    epoch=current;
  }
  function reserve(){if(entries.size===LIMIT)throw new RangeError('mapped code binding limit');}
  function install(pc,grant,entry){
    reserve();const slot=free.pop()??++highest;
    if(slot>=core.table.length)core.table.grow(Math.min(LIMIT+1-core.table.length,Math.max(32,core.table.length)));
    core.table.set(slot,entry);const row={pc,grant,slot,at:0};publish(row);entries.add(row);++work.links;
  }
  return {stable,refresh,reserve,install,get epoch(){return epoch;}};
}
