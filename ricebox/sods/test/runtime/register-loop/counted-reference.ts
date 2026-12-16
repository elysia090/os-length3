export interface CounterState {
  x: bigint; n: bigint; f: bigint; pc: bigint; last: bigint; used: number;
}
// Independent one-instruction observer for the finite guest loop.
import assert from 'node:assert/strict';
export const max=(1n<<64n)-1n, sign=1n<<63n, arith=0x8d5n;
export const mask=(v: bigint)=>v&max, signed=(v: bigint)=>BigInt.asIntN(64,v);
function arithmetic(v: bigint, w: bigint, old: bigint, dec: boolean, inc: boolean): [bigint, bigint] {
  const rhs=mask(w), value=mask(dec?v-1n:v+rhs);
  let odd=0; for(let i=0;i<8;i++)odd^=Number(value>>BigInt(i)&1n);
  const sum=signed(v)+(dec?-1n:signed(rhs));
  const af=dec?(v&15n)===0n:(v&15n)+(rhs&15n)>15n;
  const cf=dec||inc?old&1n:BigInt(v+rhs>max);
  return [value,(old&~arith)|cf|(odd?0n:4n)|(af?16n:0n)|(value===0n?64n:0n)|
          (value&sign?128n:0n)|(sum< -sign||sum>=sign?2048n:0n)];
}
export function step(s: CounterState,start: bigint,first: bigint,step: bigint,inc: boolean) {
  const dec=start+first, branch=dec+3n;
  s.last=s.pc; s.used++;
  if(s.pc===start) { [s.x,s.f]=arithmetic(s.x,step,s.f,false,inc);s.pc=dec; }
  else if(s.pc===dec) { [s.n,s.f]=arithmetic(s.n,1n,s.f,true,false);s.pc=branch; }
  else { assert.equal(s.pc,branch);s.pc=s.f&64n?branch+2n:start; }
}
