// A test-only call/width observer on the real checked payload initializer.
// It adds Wasm globals, never touches guest registers, RAM, permissions or I/O.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
const sha256=(bytes: Uint8Array)=>createHash('sha256').update(bytes).digest('hex');

export interface MeterIdentity {
  readonly bodySha256: string;
  readonly definedFunction: number;
  readonly args: readonly number[];
  readonly results: readonly number[];
  readonly lengthParameter?: number;
  readonly accessParameter?: number;
}

export function parseMeterIdentity(text: string): MeterIdentity {
  const value: unknown=JSON.parse(text);
  assert(value!==null && typeof value==='object');
  assert('bodySha256' in value && typeof value.bodySha256==='string' && /^[0-9a-f]{64}$/.test(value.bodySha256));
  assert('definedFunction' in value && natural(value.definedFunction));
  assert('args' in value && Array.isArray(value.args) && value.args.every(natural));
  assert('results' in value && Array.isArray(value.results) && value.results.every(natural));
  const lengthParameter='lengthParameter' in value ? value.lengthParameter : undefined;
  const accessParameter='accessParameter' in value ? value.accessParameter : undefined;
  assert(lengthParameter===undefined || natural(lengthParameter));
  assert(accessParameter===undefined || natural(accessParameter));
  return {bodySha256:value.bodySha256,definedFunction:value.definedFunction,args:value.args,results:value.results,lengthParameter,accessParameter};
}

function natural(value: unknown): value is number {
  return typeof value==='number' && Number.isSafeInteger(value) && value>=0;
}

export function globalWord(exports: Readonly<Record<string,unknown>>,name: string): bigint {
  const global=exports[name];
  assert(global instanceof WebAssembly.Global,`expected Wasm global ${name}`);
  const word: unknown=global.value;
  assert(typeof word==='bigint',`expected an i64 global ${name}`);
  return word;
}
const leb=(n: number)=>{const out=[];do{const b=n&127;n=Math.floor(n/128);out.push(b|(n?128:0));}while(n);return out;};
const section=(id: number,b: Uint8Array)=>Buffer.concat([Buffer.from([id,...leb(b.length)]),b]);
export const meterLoader=(input: Uint8Array,identity: MeterIdentity)=>meter(input,identity,true);
// Fixed-size routines have no dynamic width argument after optimization. Only
// count their actual calls; never synthesize an alleged observed width.
export const meterCalls=(input: Uint8Array,identity: MeterIdentity)=>meter(input,identity,false);
function meter(input: Uint8Array,identity: MeterIdentity,measureWidth: boolean){
  const b=Buffer.from(input),parts=[],types=[],functions=[];
  let at=8,globals: number|undefined,found=-1;
  const u=()=>{let n=0,s=0,v;do{v=b[at++];n+=(v&127)*2**s;s+=7;}while(v&128);return n;};
  while(at<b.length){
    const start=at,id=b[at++],end=u()+at,begin=at;
    if(id===1){let n=u();while(n--){assert.equal(b[at++],0x60);const a=u(),args=[...b.subarray(at,at+a)];at+=a;const r=u(),results=[...b.subarray(at,at+r)];at+=r;types.push({args,results});}}
    else if(id===2){let n=u();while(n--){let k=u();at+=k;k=u();at+=k;assert.equal(b[at++],0,'no imported globals');u();}}
    else if(id===3){let n=u();while(n--)functions.push(u());}
    else if(id===6)globals=u();
    else if(id===10){const n=u();for(let i=0;i<n;i++){const n=u(),body=b.subarray(at,at+n);if(sha256(body)===identity.bodySha256){assert.equal(found,-1);found=i;}at+=n;}}
    parts.push({start,id,begin,end});at=end;
  }
  assert.equal(found,identity.definedFunction);assert.ok(found>=0);assert(natural(globals));
  assert.deepEqual(types[functions[found]],{args:identity.args,results:identity.results});
  const lengthParameter=identity.lengthParameter;
  if(measureWidth){assert(lengthParameter!==undefined);assert.equal(identity.args[lengthParameter],0x7f);}
  const count=globals,total=globals+1,slots=measureWidth?32:0;
  const width=measureWidth && lengthParameter!==undefined ? [0x20,...leb(lengthParameter),0xad] : [];
  const add=(g: number,value: number[])=>[0x23,...leb(g),...value,0x7c,0x24,...leb(g)];
  const record=[];
  for(let i=0;i<slots;i++)record.push(0x23,...leb(count),0x42,i,0x51,0x04,0x40,...width,0x24,...leb(globals+2+i),0x0b);
  const meter=Buffer.from([...record,...(measureWidth?add(total,width):[]),...add(count,[0x42,1])]);
  const names=measureWidth?['__test_payload_calls','__test_payload_bytes',...Array.from({length:slots},(_,i)=>`__test_payload_${i}`)]:['__test_function_calls'];
  const out=[b.subarray(0,8)];
  for(const part of parts){
    at=part.begin;
    if(part.id===6){const n=u();const zero=Buffer.from([0x7e,1,0x42,0,0x0b]);out.push(section(6,Buffer.concat([Buffer.from(leb(n+names.length)),b.subarray(at,part.end),...Array.from({length:names.length},()=>zero)])));}
    else if(part.id===7){const n=u(),extra=[];for(const [i,name]of names.entries()){const s=Buffer.from(name);extra.push(Buffer.from([...leb(s.length),...s,3,...leb(globals+i)]));}out.push(section(7,Buffer.concat([Buffer.from(leb(n+extra.length)),b.subarray(at,part.end),...extra])));}
    else if(part.id===10){const n=u(),bodies=[Buffer.from(leb(n))];for(let i=0;i<n;i++){const k=u(),begin=at,end=at+k;if(i===found){let groups=u();while(groups--){assert.ok(u()>0);assert.ok([0x7f,0x7e,0x7d,0x7c].includes(b[at++]));}bodies.push(Buffer.from(leb(k+meter.length)),b.subarray(begin,at),meter,b.subarray(at,end));}else bodies.push(Buffer.from(leb(k)),b.subarray(begin,end));at=end;}out.push(section(10,Buffer.concat(bodies)));}
    else out.push(b.subarray(part.start,part.end));
  }
  const result=Buffer.concat(out);assert.equal(WebAssembly.validate(result),true);return result;
}
export function payloadCalls(exports: Readonly<Record<string,unknown>>){
  const calls=Number(globalWord(exports,'__test_payload_calls')),bytes=Number(globalWord(exports,'__test_payload_bytes'));
  return {calls,bytes,widths:Array.from({length:Math.min(calls,32)},(_,i)=>Number(globalWord(exports,`__test_payload_${i}`)))};
}
