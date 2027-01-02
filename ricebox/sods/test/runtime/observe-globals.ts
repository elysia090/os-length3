import assert from "node:assert/strict";
// The selectors are architectural register numbers, not Wasm global indices.
// Resolve existing state exports by name; only add export aliases. No code,
// initial value, guest effect or assertion is replaced.
export function observeGlobals(bytes: Uint8Array, globals: readonly (readonly [alias: string, register: number])[]) {
  const read = (r: {at: number}) => {
    let value=0,shift=0,b;
    do { b=bytes[r.at++]; value+=(b&127)*2**shift; shift+=7; } while(b&128);
    return value;
  };
  const encode = (n: number) => {const b=[];do{const v=n&127;n=Math.floor(n/128);b.push(v|(n?128:0));}while(n);return b;};
  const r={at:8}, named=new Map<string,number>();
  while(r.at<bytes.length){
    const start=r.at,kind=bytes[r.at++],length=read(r),end=r.at+length;
    if(kind!==7){r.at=end;continue;}
    const count=read(r),begin=r.at;
    for(let i=0;i<count;i++){
      const n=read(r),name=new TextDecoder().decode(bytes.subarray(r.at,r.at+n));r.at+=n;
      const type=bytes[r.at++],index=read(r);
      if(type===3){assert.ok(!named.has(name));named.set(name,index);}
    }
    assert.equal(r.at,end);
    const out=[...encode(count+globals.length),...bytes.subarray(begin,end)];
    for(const [alias,register] of globals){
      const key=alias==='count'&&register===13?'__test_syscall_count':register===16?'rflags':`g${register}`;
      const index=named.get(key);
      assert(index!==undefined,`real architectural export ${key}`);
      const label=Buffer.from(alias);out.push(...encode(label.length),...label,3,...encode(index));
    }
    return Buffer.concat([bytes.subarray(0,start),Uint8Array.of(7,...encode(out.length)),Uint8Array.from(out),bytes.subarray(end)]);
  }
  throw new Error('missing guest export section');
}


export {meterFunction} from './access-meter.ts';
