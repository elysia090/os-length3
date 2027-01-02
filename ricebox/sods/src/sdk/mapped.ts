import type {Bytes, CompilerInput} from './contracts.ts';
import type {MappedCodeReady, MappedContext, MappedEngine, MappedSpace, MappedStop} from '../mapped.d.mts';
/** An external process owner supplies text grants and data-memory operations.
 * All instruction, flag and retirement semantics run in the same resident CPU. */
import {defaultWorkGrant, instantiate} from './engine.ts';
const word=(value: unknown,name: string)=> {
  if(typeof value!=='bigint'||value<0n||value>0xffffffffffffffffn)throw new RangeError(`${name} must be u64`);
  return value;
};
export async function openMapped(compiler: CompilerInput,options: {readTsc?: () => bigint; cacheBytes?: number}={}): Promise<MappedEngine> {
  if(options.readTsc!==undefined)throw new TypeError('timestamp-counter instruction is outside the mapped profile');
  if(options.cacheBytes!==undefined&&options.cacheBytes!==0)throw new RangeError('cross-owner mapped retention is not yet admitted; cacheBytes must be zero');
  const module=compiler instanceof WebAssembly.Module?compiler:await WebAssembly.compile(compiler as Bytes);
  const names=new Set(WebAssembly.Module.exports(module).filter(x=>x.kind==='function').map(x=>x.name));
  for(const name of ['sods_mapped_new','sods_mapped_enter','sods_context_word'])
    if(!names.has(name))throw new TypeError(`Incompatible Sods mapped compiler: missing function export "${name}"`);
  const stats={compilations:0,reflections:1,instances:0,links:0,generations:0,retained:0,retired:0,reuses:0,rechecks:0,conflicts:0,evictions:0,entries:0,bytes:0,proofBytes:0,peakBytes:0,limit:0};
  const create=(space: MappedSpace,{entry,stack,budget=defaultWorkGrant}: {entry?: bigint; stack?: bigint; budget?: number}={}): MappedStop => {
    word(entry,'entry');word(stack,'stack');
    if(!Number.isSafeInteger(budget)||budget<0||budget>0xffffffff)throw new RangeError('mapped budget must be a u32');
    if(!(space?.memory instanceof WebAssembly.Memory)||(['find','permits','beginRead','beginWrite'] as const).some(name=>typeof space[name]!=='function'))throw new TypeError('invalid mapped address space');
    const engine=instantiate(module,()=>{throw new Error('external OS must receive all process services');},
      undefined,undefined,()=>{stats.compilations++;});
    stats.instances++;
    let active=true,lastBindings=0n,closed=false,closing=false;
    let retirementError: {cause:unknown}|undefined;
    function account() {
      const work=engine.work();
      stats.links+=Number(work.regionBindings-lastBindings);lastBindings=work.regionBindings;
    }
    function dispose() {
      if(retirementError)throw retirementError.cause;
      if(closed)return;
      if(closing)throw new Error('mapped process retirement is in progress');
      active=false;closing=true;
      try {
        try {account();} finally {engine.discard();}
        closed=true;
      }catch(cause){retirementError={cause};throw cause;}
      finally{closing=false;}
    }
    /** Retire after a failure. A trapped engine cannot retire cleanly, and the
     * failure is what the owner needs to see. */
    function abandon(error: unknown): never {
      try{dispose();}catch{ /* kept as retirementError */ }
      throw error;
    }
    function live(){if(!active)throw new Error('mapped process owner is retired');}
    function enter(state: MappedContext) {
      live();word(state?.pc,'context pc');
      const g=space.generation,grant=space.find(state.pc,g);
      if(!grant||typeof grant.window!=='function'||space.generation!==g)throw new RangeError('context entry lacks a current executable grant');
      engine.enter(state);
    }
    function advance(grant=budget): MappedStop {
      try{return next(grant);}catch(error){abandon(error);}
    }
    function next(grant: number): MappedStop {
      live();
      const stop=engine.run(grant);account();
      if(stop.code===10) {
        const call=engine.syscall(()=>advance()),check=call.memory.check;
        return Object.freeze({...call,stackPointer:engine.register(4),
          context(result: bigint){check();word(BigInt.asUintN(64,result),'syscall result');const s=engine.context();const gpr=[...s.gpr];gpr[0]=BigInt.asUintN(64,result);return Object.freeze({...s,gpr:Object.freeze(gpr)});},
          enter(state: MappedContext){check();enter(state);return advance();},
          discard(){if(active)check();dispose();},
          exit(code: number){check();const result=call.exit(code);dispose();return result;}
        });
      }
      if(stop.code===1){dispose();return Object.freeze({kind:'exit',status:stop.exit});}
      if(stop.code===6) {
        const generation=space.generation, units=engine.executionUnits(), pc=stop.pc;
        type CodePhase='request'|'preparing'|'ready'|'spent';
        let phase:CodePhase='request';
        function claim(expected:CodePhase,next:CodePhase) {
          live();
          if(phase!==expected)throw new Error('mapped code turn already consumed');
          phase=next;
        }
        const current=()=>{
          if(space.generation!==generation)throw new Error('execute generation changed during compilation request');
          if(engine.executionUnits()!==units)throw new Error('guest ran while code was parked');
        };
        const discard=(expected:CodePhase)=>{
          if(active)claim(expected,'spent');
          dispose();
        };
        async function prepare():Promise<MappedCodeReady> {
          claim('request','preparing');
          try {
            current();
            let binding=await engine.preparePending();
            if(!binding?.isCurrent())throw new Error('mapped code request is not current');
            const readyUnits=engine.executionUnits();
            current();
            phase='ready';
            return Object.freeze({kind:'code-ready',pc,units:readyUnits,
              discard(){
                if(active)claim('ready','spent');
                binding=undefined; // A retained stale receipt holds no compiled module.
                dispose();
              },
              run(nextGrant: number, checkOwner?: () => void){
                if(!Number.isSafeInteger(nextGrant)||nextGrant<=0||nextGrant>0xffffffff)
                  throw new RangeError('mapped grant must be a positive u32');
                claim('ready','spent');
                const reply=binding;
                binding=undefined;
                try {
                  const check=()=>{current();checkOwner?.();current();};
                  check();
                  if(!reply?.bind(check))throw new Error('mapped code reply is not current');
                  check();
                  return advance(nextGrant);
                }catch(error){abandon(error);}
              }});
          }catch(error){abandon(error);}
        }
        return Object.freeze({kind:'need-code',pc,units,discard:()=>discard('request'),prepare,
          async resume(){return (await prepare()).run(budget);}});
      }
      if(stop.code===0) {
        let current=true;
        const check=()=>{live();if(!current)throw new Error('mapped stop already consumed');};
        const discard=()=>{if(active)check();current=false;dispose();};
        return Object.freeze({kind:'timeslice',pc:stop.pc,discard,
          context(){check();return engine.context();},
          enter(state: MappedContext){check();enter(state);current=false;return advance();},
          resume(){check();current=false;return advance();}
        });
      }
      dispose();throw new WebAssembly.RuntimeError(`mapped execution stopped (${stop.code}) at 0x${stop.pc.toString(16)}`);
    }
    try {engine.mapped(space,entry!,stack!,(name,n)=>{stats[name]+=n;});}
    catch(error){abandon(error);}
    return advance();
  };
  return Object.assign(create,{cacheStats:()=>Object.freeze({...stats})});
}
