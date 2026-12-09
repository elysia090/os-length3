// Physical modules may be reused. A module grants no right to fetch code and
// contains no guest memory, register, or instance. Revalidate a distinct text
// binding before its module is ever linked to that process's own live CPU.
const MAX_ENTRIES=32768, DEFAULT_LIMIT=32<<20, MAX_LIMIT=256<<20;
const ordinary=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,'byteLength').get;
const view=Object.getPrototypeOf(Uint8Array.prototype), slot=name=>Object.getOwnPropertyDescriptor(view,name).get;
const backing=slot('buffer'), offset=slot('byteOffset'), length=slot('byteLength');
function source(grant,epoch,pc,requested) {
  const bytes=grant.window(epoch,pc,requested);
  if(!(bytes instanceof Uint8Array))throw new RangeError('invalid mapped instruction window');
  const buffer=backing.call(bytes),size=length.call(bytes);
  ordinary.call(buffer); // No data race with another agent or shared compiler input.
  if(!size||size>requested)throw new RangeError('invalid mapped instruction window');
  return new Uint8Array(buffer,offset.call(bytes),size);
}
function equal(a,b) {
  if(a.length!==b.length)return false;
  for(let i=0;i<a.length;i++)if(a[i]!==b[i])return false;
  return true;
}

export function mappedCache(capacity,emit,limit=DEFAULT_LIMIT) {
  if(!Number.isSafeInteger(limit)||limit<0||limit>MAX_LIMIT)throw new RangeError('invalid mapped module cache limit');
  const scopes=new WeakMap(),lru=new Set();
  let bytes=0,peakBytes=0,proofBytes=0,compilations=0,reflections=0,reuses=0,rechecks=0,conflicts=0,evictions=0;
  function remove(row) {
    if(!lru.delete(row))return;
    bytes-=row.charge;proofBytes-=row.proof.length;
    const bucket=row.bucket;
    if(bucket.parts.get(row.pc)===row)bucket.parts.delete(row.pc);
    if(!bucket.parts.size){const scope=bucket.owner.deref();if(scope&&scopes.get(scope)===bucket)scopes.delete(scope);}
  }
  function hit(row){if(lru.delete(row))lru.add(row);++reuses;return row.module;}
  function compile(grant,epoch,pc) {
    const scope=grant.reuseHint??grant;
    if((typeof scope!=='object'&&typeof scope!=='function')||scope===null)throw new TypeError('mapped reuse hint must be an object');
    const prior=scopes.get(scope)?.parts.get(pc);
    let window;
    if(prior) {
      if(prior.last.deref()===grant)return hit(prior); // one immutable binding identity
      ++rechecks;
      // A short return need not mean EOF. For an extent-dependent block,
      // compare the result of the original request, including its length.
      // A successful terminal block needs only the bytes the decoder used.
      const check=prior.exact ? (window=source(grant,epoch,pc,capacity))
        : source(grant,epoch,pc,prior.proof.length);
      if(equal(check,prior.proof)){
        prior.last=new WeakRef(grant);return hit(prior);
      }
      ++conflicts;remove(prior);
    }
    window??=source(grant,epoch,pc,capacity);
    // emit copies the authorized window into the compiler and returns a view
    // of its output. WebAssembly.compile consumes that output synchronously.
    const {code,proof,exact}=emit(pc,window);
    if(!Number.isInteger(proof)||proof<1||proof>window.length)throw new Error('invalid compiler source extent');
    const module=WebAssembly.compile(code).then(physical=>{
      ++reflections;
      return {module:physical,lanes:WebAssembly.Module.imports(physical)
        .filter(item=>item.module==='lanes').map(item=>item.name)};
    });++compilations;
    const charge=code.length+proof;
    if(charge<=limit){
      // The caller owns window. Retain only the actual proof, not a whole file
      // or the larger backing allocation of a short view.
      const displaced=scopes.get(scope)?.parts.get(pc);if(displaced)remove(displaced);
      while(lru.size>=MAX_ENTRIES||bytes+charge>limit){remove(lru.values().next().value);++evictions;}
      let bucket=scopes.get(scope);
      if(!bucket)scopes.set(scope,bucket={owner:new WeakRef(scope),parts:new Map()});
      const row={bucket,pc,proof:window.slice(0,proof),exact,charge,module,last:new WeakRef(grant)};
      lru.add(row);bucket.parts.set(pc,row);bytes+=charge;proofBytes+=proof;peakBytes=Math.max(peakBytes,bytes);
      // A failed (or externally superseded) compile is not a warm entry.
      module.catch(()=>remove(row));
    }
    return module;
  }
  return {compile,stats:()=>Object.freeze({compilations,reflections,reuses,rechecks,conflicts,evictions,entries:lru.size,bytes,proofBytes,peakBytes,limit})};
}
