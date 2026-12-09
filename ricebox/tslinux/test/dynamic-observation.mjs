// Test-only read-only code observer. It uses the current RX grant. Revocation
// tests change the actual source inode only after the real fetch has started.
export function dynamicObservation(objects,files,deny) {
  const seen=new Set(),bindings=[], audit={entry:null,bindings,revoked:null};
  const view=o=>new DataView(o.bytes.buffer,o.bytes.byteOffset,o.bytes.byteLength);
  const entry=o=>view(o).getBigUint64(24,true);
  return {audit,observe(cpu){return (space,opts)=>{
    const first=space.find(opts.entry,space.generation)?.text;
    if(first?.role!=='interpreter'||opts.entry-BigInt(first.bias)!==entry(objects[1]))throw Error('first PC is not the original interpreter entry');
    audit.entry={path:objects[1].path,elfRelative:Number(opts.entry-BigInt(first.bias))};
    function step(s) {
      if(s.kind==='exit')return s;
      let revoke=0;
      if(s.kind==='need-code') {
        const grant=space.find(s.pc,space.generation), t=grant?.text;
        if(t&&!seen.has(grant)) {
          seen.add(grant);
          const candidates=t.role==='main'?[objects[0]]:t.role==='interpreter'?[objects[1]]:objects.slice(2);
          const code=grant.window(space.generation,s.pc,48), off=t.offset+Number(s.pc)-t.address;
          const match=candidates.filter(o=>off>=0&&off+code.length<=o.bytes.length&&code.every((b,i)=>b===o.bytes[off+i]));
          if(!match.length)throw Error('live RX window differs from every original of its role');
          bindings.push({role:t.role,files:match.map(o=>o.path),fileOffset:off,relativePC:Number(s.pc)-t.bias});
        }
        if (!audit.revoked && ((deny==='retire-interpreter'&&t?.role==='interpreter')||(deny==='retire-library'&&t?.role==='library')))
          revoke=t.role==='interpreter'?1:2;
      }
      return Object.freeze({...s,resume(...args){
        const next=s.resume(...args); // mapped NeedCode fetched the window and entered the real Wasm compile
        if(revoke) {
          // Rewriting one unchanged byte creates a new real inode revision
          // without changing an instruction, the file hash, or any host file.
          const o=objects[revoke],file=files[revoke],before=file.version;
          file.write(o.bytes.length-1,o.bytes.subarray(-1));
          if(file.version!==before+1)throw Error('source revision did not change');
          audit.revoked=o.path;
        }
        return next?.then?next.then(step):step(next);
      }});
    }
    return step(cpu(space,opts));
  };}};
}
