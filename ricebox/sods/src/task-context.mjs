// Architectural snapshots contain values, never live register handles. Only a
// still-owned syscall stop may consume one to transfer to a new guest PC.
const U64=1n<<64n;
const isWord=x=>typeof x==='bigint'&&x>=0n&&x<U64;
const unsigned=x=>BigInt.asUintN(64,x);
const vector=(count,at)=>Object.freeze(Array.from({length:count},(_,i)=>at(i)));
function words(input,count,name) {
  if(!Array.isArray(input)||input.length!==count)throw new TypeError('invalid '+name+' register count');
  const result=vector(count,i=>input[i]);
  if(!result.every(isWord))throw new RangeError('invalid '+name+' register');
  return result;
}
export function taskContext(cpu,lanes,word) {
  return {
    capture(pc,result,stackAdjustment=0) {
      return Object.freeze({pc:unsigned(pc),
        gpr:vector(16,i=>unsigned(i===0&&result!==undefined?result:cpu['g'+i].value+(i===4?BigInt(stackAdjustment):0n))),
        rflags:unsigned(cpu.g16.value),fsBase:unsigned(cpu.g21.value),
        mxcsr:Number(cpu.mxcsr.value),xmm:vector(32,i=>unsigned(lanes['x'+i]?.value??0n))});
    },
    prepare(source) {
      const {pc,gpr,rflags,fsBase,mxcsr,xmm}=source;
      if(!isWord(pc)||pc>>32n||!isWord(fsBase)||fsBase>>32n||!isWord(rflags)||
         // Only the actual arithmetic, direction and fixed user flags exist.
         (rflags&~0xed7n)!==0n||(rflags&0x202n)!==0x202n||
         !Number.isInteger(mxcsr)||mxcsr<0||mxcsr>0xffff)
        throw new RangeError('invalid mapped user context');
      const regs=words(gpr,16,'general'),vectors=words(xmm,32,'XMM');
      return () => {
        for(let i=0;i<16;++i)cpu['g'+i].value=regs[i];
        cpu.g16.value=rflags;cpu.g21.value=fsBase;cpu.mxcsr.value=BigInt(mxcsr);
        for(let i=0;i<32;++i){
          const name='x'+i;
          if(lanes[name])lanes[name].value=vectors[i];
          else if(vectors[i]!==0n)lanes[name]=word(vectors[i]);
        }
        return pc;
      };
    },
  };
}
