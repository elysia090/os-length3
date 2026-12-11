import {readFileSync} from 'node:fs';
import {join} from 'node:path';
const [d,key,n]=process.argv.slice(2);
const wasm=[0,1].map(i=>readFileSync(join(d,key+'.'+i+'.wasm')));const same=wasm[0].equals(wasm[1]);const order=+n%2?[0,1]:[1,0];const times=[];
for(const k of (same?order.slice(0,1):order)){
 const t=process.hrtime.bigint();const m=await WebAssembly.compile(wasm[k]);times[k]=Number(process.hrtime.bigint()-t);if(!WebAssembly.Module.exports(m).length)throw Error('empty');}
console.log(JSON.stringify({key,same,order,times}));
