// Resolve a real function from this exact build's linker map and code bytes.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
export const sha256=b=>createHash('sha256').update(b).digest('hex');
export function locateFunction(bytes,map,symbol){
  const matches=[...map.matchAll(/^\s*-\s+([0-9a-f]+)\s+([0-9a-f]+)\s+(_ZN[^\n]+)$/gm)].filter(m=>symbol.test(m[3]));
  assert.equal(matches.length,1,'one real measurement symbol');
  const offset=parseInt(matches[0][1],16),size=parseInt(matches[0][2],16);
  const rows=[...map.split(' CODE\n')[1].split(/\n[^\n]* DATA\n/)[0]
    .matchAll(/^\s*-\s+([0-9a-f]+)\s+([0-9a-f]+)[ ]{12,}(\S[^\n]*)$/gm)];
  const codeRows=[...new Map(rows.map(row=>[row[1],row])).values()];
  let at=8,types=[],functions=[],selected,offsetDelta;
  const u=()=>{let x=0,s=0,b;do{b=bytes[at++];x+=(b&127)*2**s;s+=7;}while(b&128);return x;};
  while(at<bytes.length){
    const kind=bytes[at++],end=u()+at;
    if(kind===1){let n=u();while(n--){assert.equal(bytes[at++],0x60);
      const a=u(),args=[...bytes.subarray(at,at+a)];at+=a;
      const r=u(),results=[...bytes.subarray(at,at+r)];at+=r;types.push({args,results});}}
    else if(kind===3){let n=u();while(n--)functions.push(u());}
    else if(kind===10){const n=u();assert.equal(n,codeRows.length);
      for(let i=0;i<n;i++){
        const start=at,k=u(),body=bytes.subarray(at,at+k);
        if(i===0)offsetDelta=start-parseInt(codeRows[0][1],16);
        assert.equal(start-parseInt(codeRows[i][1],16),offsetDelta,'linker body sequence');
        assert.equal(at+k-start,parseInt(codeRows[i][2],16),'linker body length');
        if(start-offsetDelta===offset){assert.equal(at+k-start,size);selected={offset,size,
          definedFunction:i,bodySha256:sha256(body),...types[functions[i]]};}
        at+=k;
      }
    }
    at=end;
  }
  assert.ok(selected);return {...selected,residentSha256:sha256(bytes)};
}
