import assert from "node:assert/strict";
// Observe the original register values at a trap without changing any
// instruction, initializing extra globals, or extending the product API.
// Only the export section of this already emitted module is rewritten.
export function observeGlobals(bytes, globals) {
  const read = (r) => {
    let value = 0, shift = 0, b;
    do { b = bytes[r.at++]; value |= (b & 127) << shift; shift += 7; } while (b & 128);
    return value;
  };
  const encode = (x) => {
    const b = [];
    do { const n = x & 127; x >>>= 7; b.push(n | (x ? 128 : 0)); } while (x);
    return b;
  };
  const r = { at: 8 };
  while (r.at < bytes.length) {
    const start = r.at, kind = bytes[r.at++], length = read(r), end = r.at + length;
    if (kind !== 7) { r.at = end; continue; }
    const count = read(r);
    const exports = [...encode(count + globals.length), ...bytes.subarray(r.at, end)];
    for (const [name, index] of globals) {
      const label = Buffer.from(name);
      exports.push(...encode(label.length), ...label, 3, ...encode(index));
    }
    return Buffer.concat([bytes.subarray(0, start), Uint8Array.of(7, ...encode(exports.length)),
      Uint8Array.from(exports), bytes.subarray(end)]);
  }
  throw new Error("missing guest export section");
}

// Set only the module's engine memory maximum, without altering any code or
// imports. Accepted growth and engine refusal both exercise the real memory.grow.
export function limitedMemory(bytes, extraPages=1) {
  const scan={at:8};const read=()=>{
    let x=0,s=0,b;do {b=bytes[scan.at++];x+=(b&127)*2**s;s+=7;}while(b&128);return x;
  };
  while(scan.at<bytes.length) {
    const start=scan.at, kind=bytes[scan.at++], len=read(), end=scan.at+len;
    if(kind!==5){scan.at=end;continue;}
    assert.equal(read(),1);assert.equal(read(),0);const pages=read();assert.equal(scan.at,end);assert.ok(pages+extraPages<128);
    return Buffer.concat([bytes.subarray(0,start),Buffer.from([5,4,1,1,pages,pages+extraPages]),bytes.subarray(end)]);
  }
  throw new Error("missing process memory");
}

// Test-only meter for a fixture that reserves R13. Identify one original
// Wasm function by its complete signature. Only its entry is
// instrumented; guest instructions and the production API receive no counter.
export function meterFunction(bin,argsWanted,resultsWanted) {
  const b=Buffer.from(bin), leb=n=>{const a=[];do{const k=n&127;n>>>=7;a.push(k|(n?128:0));}while(n);return a;};
  let p=8,t=-1,fn=-1;
  const u=()=>{let n=0,s=0,x;do{x=b[p++];n+=(x&127)*2**s;s+=7;}while(x&128);return n;};
  while(p<b.length){
    const at=p,kind=b[p++],len=u(),next=p+len;
    if(kind===1){const n=u();for(let i=0;i<n;i++){
      assert.equal(b[p++],0x60);const k=u(),args=b.subarray(p,p+k);p+=k;const m=u(),out=b.subarray(p,p+m);p+=m;
      if(args.equals(Buffer.from(argsWanted))&&out.equals(Buffer.from(resultsWanted))){assert.equal(t,-1);t=i;}
    }}else if(kind===3){const n=u();for(let i=0;i<n;i++)if(u()===t){assert.equal(fn,-1);fn=i;}}
    else if(kind===10){
      assert.ok(fn>=0);const n=u(),bodies=[Buffer.from(leb(n))];
      for(let i=0;i<n;i++){
        const k=u(),code=b.subarray(p,p+k);p+=k;
        if(i!==fn){bodies.push(Buffer.from(leb(k)),code);continue;}
        // Keep every declared local; count at real function entry, before
        // the first opcode, for helpers with or without process-local scratch.
        const end=p; p-=k;const groups=u();
        for(let j=0;j<groups;j++){assert.ok(u()>0);assert.ok([0x7e,0x7f].includes(b[p++]));}
        const prefix=k-(end-p);assert.ok(prefix<k);p=end;
        const inc=Buffer.from([0x23,13,0x42,1,0x7c,0x24,13]); // R13 += 1, before any permission decision
        bodies.push(Buffer.from(leb(k+inc.length)),code.subarray(0,prefix),inc,code.subarray(prefix));
      }
      const payload=Buffer.concat(bodies);return Buffer.concat([b.subarray(0,at),Buffer.from([10,...leb(payload.length)]),payload,b.subarray(next)]);
    }
    p=next;
  }
  assert.fail("no matching Wasm body to meter");
}
