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
// A named board is closed: a misspelled option or requested disk must not
// silently boot a different computer. Anonymous component selection is unchanged.
const ramPc=Object.freeze({name:'ram-uart-pc-v1',legacyClock:true,serial:true});
const boardInputs=new Set(['profile','frames','physicalBits','ram','entry','bootArgument','pageSource','linux']);
const pageInputs=new Set(['first','count']);
function closedRecord(record,keys,label){
  if(!record||typeof record!=='object')throw new TypeError(label+' requires an own option record');
  const proto=Object.getPrototypeOf(record);
  if(proto!==null&&proto!==Object.prototype)throw new TypeError(label+' requires a local plain or null-prototype option record');
  for(const k of Reflect.ownKeys(record))
    if(!keys.has(k))throw new TypeError('option not available on '+label+': '+String(k));
  // Never take even a recognized field from Object.prototype.
  for(const k of keys)
    if(!Object.hasOwn(record,k)&&k in record)throw new TypeError(label+' requires own option '+k);
}
// Byte transport only. The Wasm loader validates the Linux header, plans
// physical ownership, installs the GDT/zero page and enters protected mode.
const kernelFields=new Set(['image','initrd','commandLine']), headerAt=0x1f1, headerEnd=0x282;
function linuxInputs(input){
  closedRecord(input,kernelFields,'Linux kernel input');
  const {image,initrd,commandLine}=input;
  const sources=[privateBytes(image),initrd===undefined?new Uint8Array():privateBytes(initrd),
    commandLine===undefined?new Uint8Array():privateBytes(commandLine)];
  if(sources[0].byteLength<headerEnd||sources.some(v=>v.byteLength>0xffffffff))
    throw new RangeError('kernel inputs must contain the setup header and fit the 32-bit transfer ABI');
  return sources;
}
function startLinux(e,input){
  const header=e.linuxHeader();
  if(!header)throw new Error('Linux header staging unavailable');
  new Uint8Array(e.memory.buffer,header,headerEnd-headerAt).set(input[0].subarray(headerAt,headerEnd));
  const plan=e.linuxPlan(...input.map(x=>x.byteLength));
  if(!plan)throw new RangeError('unsupported Linux boot header or physical layout');
  const spans=new DataView(e.memory.buffer,plan,3*12);
  for(const i of [2,0,1]){
    const row=i*12,from=spans.getUint32(row,true),to=spans.getUint32(row+4,true),size=spans.getUint32(row+8,true);
    if(size)new Uint8Array(e.memory.buffer,to,size).set(input[i].subarray(from,from+size));
    if(i===2&&!e.linuxCommandReady())throw new RangeError('embedded NUL in Linux command line');
  }
  if(!e.linuxStart())throw new RangeError('invalid Linux command line or entry state');
}

const owners=Object.freeze([null,'pic','pit','com1']); // ioOwner, the actual Wasm port decoder
function selectBoard(options){
  const name=options.profile;
  if(name===undefined)return null;
  if(name!==ramPc.name)throw new RangeError('unknown machine profile');
  closedRecord(options,boardInputs,ramPc.name);
  return ramPc;
}
function installedBoard(e,frames){
  return Object.freeze({name:ramPc.name,ramBytes:frames*4096,portOwner(port){
    if(!Number.isInteger(port)||port<0||port>65535)throw new RangeError('16-bit I/O port');
    return owners[e.ioOwner(port)];
  }});
}
async function machineModule(compiler){
  const core=compiler instanceof WebAssembly.Module?compiler:await WebAssembly.compile(compiler);
  if(WebAssembly.Module.imports(core).length)throw new TypeError('unexpected machine imports');
  return core;
}

export async function openMachine(compiler){
  return machineFactory(await machineModule(compiler), false);
}

const supervisorInputs=new Set(['frames','physicalBits','ram','entry','bootArgument','timer']);
const timerInputs=new Set(['now','first','period']);
const u64max=0xffff_ffff_ffff_ffffn;
const unsigned64=n=>typeof n==='bigint'&&n>=0n&&n<=u64max;
const fromWasm64=n=>BigInt.asUintN(64,n);
const supervisorAbi=1;
const supervisorExports=['protectedSupervisorAbi','irqBoundaryEnable','irqBoundaryPeriodic',
  'irqBoundaryPeriodicEnd','irqBoundaryDrive','irqBoundaryPoll','irqBoundaryTake','irqBoundaryField'];

function ownDataOptions(record, keys, label){
  closedRecord(record, keys, label);
  const copy=Object.create(null);
  for(const key of Reflect.ownKeys(record)){
    const field=Object.getOwnPropertyDescriptor(record,key);
    if(!field||!keys.has(key)||!Object.hasOwn(field,'value'))
      throw new TypeError(label+' requires own data options');
    copy[key]=field.value;
  }
  return copy;
}

// The separate entry cannot silently fall back to the ordinary CPU or board.
export async function openProtectedSupervisor(compiler){
  const core=await machineModule(compiler);
  const functions=new Set(WebAssembly.Module.exports(core).filter(e=>e.kind==='function').map(e=>e.name));
  if(supervisorExports.some(name=>!functions.has(name)))throw new TypeError('periodic protected supervisor unavailable');
  return machineFactory(core, true);
}

function machineFactory(core, supervisor){
  return function machine(options){
    let timer;
    if(supervisor){
      options=ownDataOptions(options,supervisorInputs,'protected supervisor');
      timer=ownDataOptions(options.timer,timerInputs,'protected supervisor timer');
      const {now,first,period}=timer;
      if(!unsigned64(now)||!unsigned64(first)||!unsigned64(period)||first<now||period===0n)
        throw new RangeError('unsigned timer horizon and positive period');
    }
    const board=selectBoard(options);
    const linux=Object.hasOwn(options,'linux');
    if(linux&&(!board||['ram','entry','bootArgument','pageSource'].some(k=>Object.hasOwn(options,k))))
      throw new TypeError('Linux entry owns boot RAM and requires the named board');
    const {frames,physicalBits,entry,bootArgument=0,pageSource=null}=options;
    const {legacyClock=false,serial=false}=board??options;
    if(board&&pageSource!==null)closedRecord(pageSource,pageInputs,'physical page source');
    if(!Number.isInteger(frames)||frames<1||frames>262144||!Number.isInteger(physicalBits)||physicalBits<36||physicalBits>52||
       (!linux&&(typeof entry!=='bigint'||entry<0n||entry>0xffffffffn||!Number.isInteger(bootArgument)||bootArgument<0||bootArgument>0xffffffff)))
      throw new RangeError('bounded machine geometry and protected entry');
    if(typeof legacyClock!=='boolean'||typeof serial!=='boolean')throw new TypeError('boolean clock/serial selection');
    const inputs=linux?linuxInputs(options.linux):null;
    const bytes=linux?null:privateBytes(options.ram);
    if(bytes&&bytes.length>frames*4096)throw new RangeError('physical seed exceeds the declared machine');
    let first=0,count=0;
    if(pageSource!==null){
      ({first,count}=pageSource);
      if(!Number.isInteger(first)||!Number.isInteger(count)||first<0||count<1||count>frames||first>frames-count||bytes.length>first*4096)
        throw new RangeError('source frames must be inside RAM and disjoint from the supplied boot prefix');
    }
    const owner=(count||serial)?deviceOwner():null;
    const e=new WebAssembly.Instance(core).exports;
    if(supervisor&&e.protectedSupervisorAbi()!==supervisorAbi)
      throw new TypeError('unsupported protected supervisor ABI');
    if(board&&typeof e.ioOwner!=='function')throw new TypeError('compiler does not provide the requested board');
    if(!e.initPhysical(frames,physicalBits))throw new RangeError('physical geometry');
    if(bytes){const p=e.seedRange(0n,bytes.length);if(!p)throw new RangeError('physical seed range');
      new Uint8Array(e.memory.buffer,p,bytes.length).set(bytes);}
    if(legacyClock&&!e.enableLegacyClock())throw new Error('legacy clock not initialized');
    if(count&&!e.enablePageSource(first,count))throw new RangeError('physical page source');
    if(serial&&!e.enableUart())throw new Error('serial not initialized');
    if(linux)startLinux(e,inputs);
    else if(!e.boot32(entry,bootArgument))throw new RangeError('protected entry');
    const table=e.__indirect_function_table,base=table.grow(e.unitCapacity());
    if(!e.bindUnitTable(base))throw new Error('machine Wasm table not bound');
    if(supervisor){
      const {now,first,period}=timer;
      if(!e.irqBoundaryEnable(now)||!e.irqBoundaryPeriodic(first,period))
        throw new Error('protected supervisor timer not initialized');
      return supervisorEndpoint(e);
    }
    let busy=false;
    const device=owner?deviceEndpoint(e,frames,owner,()=>busy):null;
    return Object.freeze({
      ...(board?{profile:installedBoard(e,frames)}:null),
      async run({maxUnits=4096,untilInterruptible=false}={}){
        if(busy||device?.replying())throw new Error('machine is running');
        if(!Number.isSafeInteger(maxUnits)||maxUnits<1||maxUnits>1000000)throw new RangeError('positive unit budget');
        if(typeof untilInterruptible!=='boolean')throw new TypeError('boolean interrupt-window request');
        busy=true;
        try{
          e.requestWindow(untilInterruptible);
          let n=0,publicationRaces=0;
          while(n<maxUnits&&!e.cpuStatus()){
            const used=e.dispatchUnits(maxUnits-n);n+=used;
            if(e.cpuStatus()){
              if(linux&&e.deliverLinuxFault()){if(!used)++n;continue;}
              break;
            }
            if(n===maxUnits)break;
            const size=e.compileUnit();
            if(!size){
              if(!e.cpuStatus())throw new Error('compiler produced neither a unit nor a machine stop');
              if(linux&&e.deliverLinuxFault()){++n;continue;}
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
          const stop=e.cpuStatus(),status=['budget','halt','fault','unsupported','bus','interrupt-window','clock-limit','device','retired','device-limit','device','exception-entry'][stop];
          const ticket=status==='device'?device.request():null;
          const result={status,units:n,ip:BigInt.asUintN(64,e.readRip()),vector:e.cpuVector(),error:e.cpuError()};
          if(ticket)result.request=ticket;
          return Object.freeze(result);
        }finally{busy=false;}
      },
      devices:device?.public??null,
      clock:()=>legacyClock?Object.freeze({ticks:BigInt.asUintN(64,e.clockTicks()),nextPitEdge:e.nextPitEdge()||null,delivered:BigInt.asUintN(64,e.deliveredIrqs())}):null,
      advanceTicks(n){
        if(!legacyClock||busy||device?.replying())throw new Error('clock disabled or running');
        if(typeof n!=='bigint'||n<0n||n>(1n<<64n)-1n||!e.advanceTime(n))throw new RangeError('unsigned clock horizon');
      },
      setIrqLine(irq,high){
        if(!legacyClock||busy||device?.replying())throw new Error('clock disabled or running');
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

const boundaryStatus=[null,'budget','notification','precise-fence','clock-limit',
  'machine-stop','awaiting-supervisor','notification-limit'];
const boundaryPhase=['idle','scheduled','pending','notification'];

function supervisorEndpoint(e){
  const field=i=>fromWasm64(e.irqBoundaryField(i));
  const snapshot=()=>({
    ip:fromWasm64(e.readRip()), now:field(0), phase:boundaryPhase[Number(field(4))],
    next:field(9)!==0n?field(10):null,
  });
  function observe(maxUnits){
    const wasRunning=e.cpuStatus()===0;
    const outcome=maxUnits===null?e.irqBoundaryPoll():e.irqBoundaryDrive(maxUnits);
    const status=boundaryStatus[outcome];
    if(!status)throw new Error('protected supervisor execution unavailable');
    // Waiting and terminal reentry have not written a new Rust result.
    const progressed=maxUnits!==null&&wasRunning&&status!=='awaiting-supervisor';
    return Object.freeze({
      status, units:progressed?Number(field(1)):0, retired:progressed?Number(field(2)):0,
      ...snapshot(), vector:e.cpuVector(), error:e.cpuError(),
    });
  }
  return Object.freeze({
    run(maxUnits=4096){
      if(!Number.isSafeInteger(maxUnits)||maxUnits<1||maxUnits>1000000)
        throw new RangeError('positive unit budget');
      return observe(maxUnits);
    },
    poll:()=>observe(null),
    snapshot:()=>Object.freeze(snapshot()),
    takeNotification:()=>fromWasm64(e.irqBoundaryTake())||null,
    cancelTimer:()=>!!e.irqBoundaryPeriodicEnd(),
    readGpr(i){
      if(!Number.isInteger(i)||i<0||i>=8)throw new RangeError('32-bit register index');
      return fromWasm64(e.readGpr(i));
    },
    readFlags:()=>fromWasm64(e.readFlags()),
    physical8(address){
      if(!unsigned64(address))throw new RangeError('unsigned physical address');
      return e.getPhysical8(address);
    },
  });
}

// The owner can copy one typed result, never a caller-selected physical
// address. IDs are preserved exactly across structured clone / Worker ports.
function deviceOwner(){
  if(typeof globalThis.crypto?.randomUUID!=='function')throw new Error('secure random device-owner identity required');
  return globalThis.crypto.randomUUID();
}
function deviceEndpoint(e,frames,owner,running){
  let closed=false,active=false;
  const id64=x=>BigInt.asUintN(64,x);
  const ticket=(id,kind,data)=>Object.freeze({owner,id:id64(id),kind,...data});
  function request(){
    const kind=e.deviceKind(),id=e.deviceId(),v=e.deviceValue();
    if(kind===1)return ticket(id,'physical-page',{frame:v,length:4096});
    if(kind===2||kind===4)return ticket(id,kind===2?'uart-tx':'uart-drain',{port:0x3f8,byte:v,length:1});
    return null;
  }
  const octet=n=>Number.isInteger(n)&&n>=0&&n<=255;
  const api=Object.freeze({
    receiveCredit(){
      if(running()||active||closed)return null;
      const id=e.offerRx();return id?ticket(id,'uart-rx',{port:0x3f8,length:1}):null;
    },
    beginTransmit(t){
      if(closed||active||running()||!t)return null;
      active=true;
      try{
        const {owner:to,id,kind,length,port,byte}=t;
        if(to!==owner||typeof id!=='bigint'||id<=0n||id>0xffffffffffffffffn||kind!=='uart-tx'||length!==1||port!==0x3f8||!octet(byte))return null;
        const drain=e.beginTransmit(id,byte);
        return drain?ticket(drain,'uart-drain',{port,byte,length:1}):null;
      }finally{active=false;}
    },
    reply(t,value){
      if(closed||active||running()||!t)return false;
      active=true;
      try{
        const {owner:to,id,kind,length}=t;
        if(to!==owner||typeof id!=='bigint'||id<=0n||id>0xffffffffffffffffn)return false;
        if(kind==='physical-page'){
          const frame=t.frame;
          if(length!==4096||!Number.isInteger(frame)||frame<0||frame>=frames)return false;
          const dst=e.pageDestination(id,frame);if(!dst)return false;
          let page;try{page=privateBytes(value);}catch{return false;}
          if(page.byteLength!==4096)return false;
          new Uint8Array(e.memory.buffer,dst,4096).set(page);
          return !!e.installPage(id,frame);
        }
        if(length!==1||t.port!==0x3f8)return false;
        if(kind==='uart-rx')return octet(value)&&!!e.receiveByte(id,value);
        if(kind==='uart-tx'||kind==='uart-drain'){
          const byte=t.byte;if(value!==true||!octet(byte))return false;
          return kind==='uart-tx'?!!e.acknowledgeTx(id,byte):!!e.finishDrain(id,byte);
        }
        return false;
      }finally{active=false;}
    },
    retire(){
      if(closed||active||running())return false;
      closed=true;e.retireDevices();return true;
    }
  });
  return {public:api,request,replying:()=>active};
}
