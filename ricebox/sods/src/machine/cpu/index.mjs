// CPU state, decoder, instruction lowering, flags, paging and privileged
// effects belong to Wasm. The host only instantiates Wasm bytes and schedules
// bounded translated units. No host CPU flags, MSRs or process APIs are read.
const typed=Object.getPrototypeOf(Uint8Array.prototype);
const get=(prototype,key)=>Object.getOwnPropertyDescriptor(prototype,key).get;
const byteLength=get(typed,'byteLength'),byteOffset=get(typed,'byteOffset'),backing=get(typed,'buffer');
const typedName=get(typed,Symbol.toStringTag),ordinaryBufferSize=get(ArrayBuffer.prototype,'byteLength');
function privateBytes(input){
  if(typedName.call(input)!=='Uint8Array')throw new TypeError('private physical image required');
  const buffer=backing.call(input);
  ordinaryBufferSize.call(buffer); // real ArrayBuffer brand, rejects SharedArrayBuffer in any realm
  return new Uint8Array(buffer,byteOffset.call(input),byteLength.call(input)); // rejects detached input
}
export async function openMachine(compiler){
  const core=compiler instanceof WebAssembly.Module?compiler:await WebAssembly.compile(compiler);
  if(WebAssembly.Module.imports(core).length)throw new TypeError('unexpected machine imports');
  return function machine({frames,physicalBits,ram,entry,bootArgument=0,legacyClock=false}){
    if(!Number.isInteger(frames)||frames<1||frames>262144||!Number.isInteger(physicalBits)||physicalBits<36||physicalBits>52
       ||typeof entry!=='bigint'||entry<0n||entry>0xffffffffn||!Number.isInteger(bootArgument)||bootArgument<0||bootArgument>0xffffffff)
      throw new RangeError('bounded machine geometry and protected entry');
    if(typeof legacyClock!=='boolean')throw new TypeError('boolean legacyClock selection');
    const bytes=privateBytes(ram);
    if(bytes.length>frames*4096)throw new RangeError('physical seed exceeds the declared machine');
    const e=new WebAssembly.Instance(core).exports;
    if(!e.initPhysical(frames,physicalBits))throw new RangeError('physical geometry');
    const p=e.seedRange(0n,bytes.length);if(!p)throw new RangeError('physical seed range');
    new Uint8Array(e.memory.buffer,p,bytes.length).set(bytes); // one synchronous owned copy; no input reread
    if(legacyClock&&!e.enableLegacyClock())throw new Error('legacy clock not initialized');
    if(!e.boot32(entry,bootArgument))throw new RangeError('protected entry');
    const table=e.__indirect_function_table,base=table.grow(e.unitCapacity());
    if(!e.bindUnitTable(base))throw new Error('machine Wasm table not bound');
    let busy=false;
    return Object.freeze({
      async run({maxUnits=4096,untilInterruptible=false}={}){
        if(busy)throw new Error('machine is running');
        if(!Number.isSafeInteger(maxUnits)||maxUnits<1||maxUnits>1000000)throw new RangeError('positive unit budget');
        if(typeof untilInterruptible!=='boolean')throw new TypeError('boolean interrupt-window request');
        busy=true;
        try{
          e.requestWindow(untilInterruptible);
          let n=0,publicationRaces=0;
          while(n<maxUnits&&!e.cpuStatus()){
            n+=e.dispatchUnits(maxUnits-n);
            if(n===maxUnits||e.cpuStatus())break;
            const size=e.compileUnit();
            if(!size){
              if(!e.cpuStatus())throw new Error('compiler produced neither a unit nor a machine stop');
              break;
            }
            // Compilation snapshots its BufferSource. All x86 lookup, retirement
            // and dispatch stay inside Wasm; this links only a requested unit.
            const code=await WebAssembly.compile(new Uint8Array(e.memory.buffer,e.unitAddress(),size));
            const unit=await WebAssembly.instantiate(code,{cpu:e});
            const id=e.installUnit();
            if(id){table.set(base+id-1,unit.exports.execute);publicationRaces=0;}
            else if(++publicationRaces>1)throw new Error('code changed during consecutive single-owner publications');
          }
          const status=['budget','halt','fault','unsupported','bus','interrupt-window','clock-limit'][e.cpuStatus()];
          return Object.freeze({status,units:n,ip:BigInt.asUintN(64,e.readRip()),vector:e.cpuVector(),error:e.cpuError()});
        }finally{busy=false;}
      },
      clock:()=>legacyClock?Object.freeze({ticks:BigInt.asUintN(64,e.clockTicks()),nextPitEdge:e.nextPitEdge()||null,delivered:BigInt.asUintN(64,e.deliveredIrqs())}):null,
      advanceTicks(n){
        if(!legacyClock||busy)throw new Error('clock disabled or running');
        if(typeof n!=='bigint'||n<0n||n>(1n<<64n)-1n||!e.advanceTime(n))throw new RangeError('unsigned clock horizon');
      },
      setIrqLine(irq,high){
        if(!legacyClock||busy)throw new Error('clock disabled or running');
        if(!Number.isInteger(irq)||irq<0||irq>15||typeof high!=='boolean'||!e.setIrqLine(irq,+high))
          throw new RangeError('external IRQ pin (0 is PIT, 2 is cascade)');
      },
      readGpr:i=>BigInt.asUintN(64,e.readGpr(i)),readFlags:()=>BigInt.asUintN(64,e.readFlags()),
      control:i=>BigInt.asUintN(64,e.controlValue(i)),segment:(i,field)=>BigInt.asUintN(64,e.segmentValue(i,field)),
      task:field=>BigInt.asUintN(64,e.taskValue(field)),
      table:(i,field)=>BigInt.asUintN(64,e.tableValue(i,field)),mode:()=>e.modeBits(),
      physical8:gpa=>e.getPhysical8(gpa),work:()=>({emitted:e.unitsEmitted(),decoded:e.instructionsDecoded(),linked:e.unitLinks(),hits:e.unitHits(),watchedWrites:e.watchedPageWrites(),dispatches:e.dispatchCalls(),stringGrants:e.stringGrants(),stringBatches:e.stringBatches(),
        writeDrops:e.codeWriteDrops(),mapDrops:e.codeMapDrops(),watchEvictions:e.codeWatchEvictions(),slotEvictions:e.unitSlotEvictions(),
        writeChecks:e.codeWriteChecks(),mapRequests:e.codeMapRequests(),tlbDrops:e.invalidatedTlbEntries(),walks:e.walkCount()})
    });
  };
}
