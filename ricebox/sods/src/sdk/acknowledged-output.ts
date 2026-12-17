import type {EngineExports} from './abi.ts';
import type {Bytes, RunOptions} from './contracts.ts';
import type {ProgramImage} from './image.ts';
import type {
  AcknowledgedSession, OutputEndpoint, OutputHandle, OutputInbox, OutputReply, OutputStatus, OutputStop
} from '../acknowledged-output.d.mts';

type OutputEffect = 'submit' | 'query';
type InboxResponse = { kind: 'committed' | 'already-committed'; receipt: Bytes }
  | { kind: 'ready' | 'not-recorded' | 'full' | 'refused'; receipt?: undefined };
type InboxRequest = { protocol?: string } & (
  { kind: 'open'; owner: unknown; realm?: readonly bigint[] }
  | { kind: OutputEffect; wire: Bytes }
);
interface InboxRecord { sequence: bigint; count: number; charged: number; wire: Bytes }
type InboxPacket = { owner: bigint; realm: OutputEndpoint['realm'] } | { wire: Bytes };
/** Explicit, live-receiver stdout. Host roles are byte transport and holding a
 * committed inbox; the existing Rust CPU owns all guest state and transitions. */
import {attach} from './engine.ts';
import {imageState} from './image.ts';
import {recordCompilation, recordWork} from './work.ts';

const version = 'sods-output-inbox/1';
const header = 48, limit = 4096;
const kinds = new Set<string>(['committed', 'already-committed', 'not-recorded', 'full', 'refused']);
const u64 = (value: unknown): value is bigint => typeof value === 'bigint' && value > 0n && value <= 0xffffffffffffffffn;
const equal = <T>(a: ArrayLike<T> & {every(predicate: (value: T, index: number) => boolean): boolean}, b: ArrayLike<T>) => a.length === b.length && a.every((byte, i) => byte === b[i]);

// The canonical Rust sender produces these bytes. This is decoding only the
// receiver-side framing, not calling/decoding a guest or constructing its result.
function offered(bytes: unknown, realm: OutputEndpoint["realm"], owner: bigint | undefined) {
  if (!(bytes instanceof Uint8Array) || bytes.length <= header || bytes.length > header + limit)
    return null;
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (v.getUint32(0, true) !== 0x314f5341 ||
      v.getBigUint64(4, true) !== realm[0] || v.getBigUint64(12, true) !== realm[1] ||
      v.getUint32(20, true) !== 1 || v.getUint32(24, true) !== 1 ||
      v.getBigUint64(28, true) !== owner || v.getUint32(44, true) !== bytes.length - header)
    return null;
  const sequence = v.getBigUint64(36, true);
  return sequence === 0n ? null : {sequence, length: bytes.length - header};
}
function credential() {
  const realm = Array.from(crypto.getRandomValues(new BigUint64Array(2))) as [bigint, bigint];
  if (realm[0] === 0n && realm[1] === 0n) throw new Error('empty local inbox identity');
  return Object.freeze(realm);
}
function shape(value: number, minimum: number, maximum: number, name: string) {
  if (!Number.isSafeInteger(value) || value < minimum || value > maximum)
    throw new RangeError(`invalid ${name}`);
}

/** A live, committed output buffer with one explicit producer endpoint. Callers
 * observe only accepted bytes. This receiver is not a terminal callback/PTY. */
export function createOutputInbox({maxAccepted = limit, maxRecords = 1024, maxLedgerBytes = 1024 * 1024} = {}): OutputInbox {
  shape(maxAccepted, 0, limit, 'accepted prefix');
  shape(maxRecords, 1, 65536, 'inbox record capacity');
  shape(maxLedgerBytes, header + 5, 64 * 1024 * 1024, 'inbox storage capacity');
  const realm = credential();
  const records: InboxRecord[] = [];
  let channel: MessageChannel | undefined, owner: bigint | undefined, closed = false;
  function accept(kind: OutputEffect, bytes: Bytes): InboxResponse {
    const q = offered(bytes, realm, owner);
    if (!q) return {kind:'refused'};
    const last = records.at(-1);
    if (last?.sequence === q.sequence) {
      return equal(last.wire.subarray(0, -4), bytes)
        ? {kind:'already-committed', receipt:last.wire.slice()} : {kind:'refused'};
    }
    if (q.sequence !== (last?.sequence ?? 0n) + 1n) return {kind:'refused'};
    if (kind === 'query') return {kind:'not-recorded'};
    const charged = (last?.charged ?? 0) + (bytes).length + 4;
    if (records.length >= maxRecords || charged > maxLedgerBytes) return {kind:'full'};
    const count = Math.min(q.length, maxAccepted);
    const wire = new Uint8Array((bytes).length + 4);
    wire.set(bytes);
    new DataView(wire.buffer).setUint32((bytes).length, count, true);
    // One append is BOTH the externally visible prefix AND its exact terminal
    // receipt. No user callback, await, allocation of another effect or separate
    // append lies between them. Readers project only from this committed list.
    records.push(Object.freeze({sequence:q.sequence, count, charged, wire}));
    return {kind:'committed', receipt:wire.slice()};
  }
  function connect() {
    if (closed || channel) throw new Error('output inbox has already been attached');
    channel = new MessageChannel();
    const {port1, port2} = channel;
    port1.onmessage = ({data}: MessageEvent<InboxRequest | undefined>) => {
      if (closed || data?.protocol !== version) return;
      let response: InboxResponse;
      if (data.kind === 'open') {
        response = {kind: owner === undefined && u64(data.owner) && equal(realm, data.realm ?? [])
          ? 'ready' : 'refused'};
        if (response.kind === 'ready') owner = data.owner as bigint;
      } else if (['submit','query'].includes(data.kind) && owner !== undefined) {
        response = accept(data.kind, data.wire);
      } else response = {kind:'refused'};
      const receipt = response.receipt;
      port1.postMessage({protocol:version, ...response}, receipt ? [receipt.buffer] : []);
    };
    return Object.freeze({port:port2, realm}); // Explicit transferable capability.
  }
  function read() {
    const size = records.reduce((n, record) => n + record.count, 0);
    const output = new Uint8Array(size);
    let at = 0;
    for (const {wire, count} of records) {
      output.set(wire.subarray(header, header + count), at);
      at += count;
    }
    return output;
  }
  return Object.freeze({connect, read, records(){
    return records.map(({sequence,count}) => Object.freeze({sequence, count}));
  }, close(){
    // The host must call this only after its guest's successful close. Closing
    // this live authority never authorizes a guest fallback or a new receiver.
    closed = true;
    channel?.port1.close();
  }});
}

function connectPeer(endpoint: OutputEndpoint) {
  if (!endpoint || !Array.isArray(endpoint.realm) || endpoint.realm.length !== 2 ||
      !endpoint.realm.every(x=>typeof x==='bigint' && x>=0n && x<=0xffffffffffffffffn) ||
      !(endpoint.port instanceof MessagePort)) throw new TypeError('expected a real output inbox endpoint');
  const port = endpoint.port, realm = Object.freeze([...endpoint.realm] as [bigint, bigint]);
  let response: {resolve(value: InboxResponse): void; reject(reason: unknown): void} | undefined, closed = false;
  port.onmessage = ({data}: MessageEvent<(InboxResponse & {protocol?: string}) | undefined>) => {
    if (!response || data?.protocol !== version) return;
    const {resolve} = response;
    response = undefined;
    resolve(data);
  };
  const disconnected = () => {
    closed = true;
    response?.reject(new Error('the live output inbox stopped responding'));
    response = undefined;
  };
  port.onmessageerror = disconnected;
  // Node supports close events; browser peers can be silent. A silent peer is
  // never interpreted as proof of non-delivery. No timeout changes Rust state.
  port.addEventListener('close',disconnected);
  return Object.freeze({realm,
    request(kind: 'open' | OutputEffect, packet: InboxPacket, transfer: Transferable[] = []): Promise<InboxResponse> {
      if (closed || response) throw new Error('output inbox is closed or already has a request');
      return new Promise<InboxResponse>((resolve,reject) => {
        response = {resolve,reject};
        try {port.postMessage({protocol:version,kind,...packet},transfer);}
        catch (error) {response=undefined;reject(error);}
      });
    }, close(){disconnected();port.close();},
  });
}

/** Start a feature-built owned Image on the normal core. The outer owner is in
 * control of finite grants, optional cold preparation and paused I/O. */
export async function startAcknowledgedOutput(image: ProgramImage, endpoint: OutputEndpoint, options: RunOptions = {}): Promise<AcknowledgedSession> {
  const state = imageState(image);
  if (!state) throw new TypeError('expected an owned Sods Image');
  const module = await image.module();
  if (!WebAssembly.Module.exports(module).some(e=>e.name==='sods_ack_enable'))
    throw new TypeError('expected an Image made with sods/compiler-acknowledged.wasm');
  if (options.files !== undefined) throw new TypeError('set the input namespace on the Image');
  // Other output services are outside this explicit profile. The existing `run`
  // entry and its synchronous callback remain the route for ordinary sinks.
  const e = new WebAssembly.Instance(module, {io:{write(){
    throw new Error('synchronous write is not an acknowledged inbox');
  }}}).exports as EngineExports;
  const cpu = attach(e, options, state.learning, ()=>recordCompilation(state.work));
  const record = recordWork(state.work,cpu);
  let peer: ReturnType<typeof connectPeer> | undefined;
  const owner = e.sods_owner();
  try {
    peer = connectPeer(endpoint);
    cpu.start(options);
    cpu.compileEntries();
    const ready = await peer.request('open',{owner,realm:peer.realm});
    if (ready.kind!=='ready' || e.sods_ack_enable(owner,...peer.realm)!==1)
      throw new Error('this live output inbox did not admit the owner');
  } catch (error) {
    peer?.close();
    cpu.releaseLearning();
    throw error;
  }
  const word = (n: number) => BigInt.asUintN(64,e.sods_ack_word(owner,n));
  const keys = new WeakMap<OutputHandle, bigint>();
  let local: bigint | undefined, handle: OutputHandle | undefined, closed = false, compiling = false;
  function active(){if(closed)throw new Error('acknowledged execution is closed');}
  function key(value: OutputHandle) {
    active();
    const id=keys.get(value);
    if(id===undefined)throw new TypeError('foreign output reservation');
    return id;
  }
  function status(): OutputStatus {
    active();
    const current=word(1);
    if (current!==local) {
      local=current;
      handle=current===0n ? undefined : Object.freeze({});
      if(handle)keys.set(handle,current);
    }
    return Object.freeze({phase:(['idle','prepared','unknown','confirmed'] as const)[Number(word(0))],
      reservation:current, sequence:word(2), issued:word(3), handle,
      pc:BigInt.asUintN(64,e.sods_pc()), rax:cpu.register(0),
      retired:BigInt.asUintN(64,e.sods_work(0)), units:cpu.executionUnits()});
  }
  async function contact(kind: OutputEffect,id: bigint): Promise<OutputReply> {
    active();
    const descriptor=BigInt.asUintN(64,e.sods_ack_wire(owner,id));
    if (!descriptor) throw new Error('output reservation is no longer awaiting this inbox');
    // Owned bytes cross this await. There is no retained Wasm memory view.
    const wire=new Uint8Array(e.memory.buffer,Number(descriptor&0xffffffffn),Number(descriptor>>32n)).slice();
    const reply=await peer!.request(kind,{wire},[wire.buffer]);
    if (!kinds.has(reply.kind)) throw new Error('invalid live inbox response');
    if (reply.kind!=='committed' && reply.kind!=='already-committed') return Object.freeze({kind:reply.kind as Exclude<InboxResponse['kind'], 'ready' | 'committed' | 'already-committed'>});
    const bytes=reply.receipt;
    if (!(bytes instanceof Uint8Array) || bytes.length <= header + 4 || bytes.length > header + limit + 4)
      throw new Error('invalid live inbox receipt');
    return Object.freeze({kind:reply.kind, acknowledge(){
      active();
      const p=e.sods_input(bytes.length)>>>0;
      if (!p) throw new Error('receipt capacity');
      new Uint8Array(e.memory.buffer,p,bytes.length).set(bytes);
      return e.sods_ack_accept(owner,id)===1;
    }});
  }
  return Object.freeze({status,
    step(budget = 8192): OutputStop {
      active();
      if(compiling)throw new Error('cold preparation is pending');
      const stop=cpu.run(budget,true);
      record();
      if(stop.code===0)return Object.freeze({kind:'budget'});
      if(stop.code===1)return Object.freeze({kind:'exit',status:stop.exit});
      if(stop.code===10 && word(0)) return Object.freeze({kind:'write',...status()}) as OutputStop;
      if(stop.code===6){
        compiling=true;
        let live=true;
        return Object.freeze({kind:'need-code',async resume(){
          active();
          if(!live)throw new Error('cold preparation already consumed');
          live=false;
          try {if(!await cpu.compilePending())throw new Error('cold preparation not current');record();}
          finally {compiling=false;}
        }});
      }
      throw new WebAssembly.RuntimeError(`guest execution stopped (${stop.code}) at 0x${stop.pc.toString(16)}`);
    },
    abort(value: OutputHandle){return e.sods_ack_abort(owner,key(value))===1;},
    issue(value: OutputHandle){
      const id=key(value);
      if(e.sods_ack_issue(owner,id)!==1)return null;
      return Object.freeze({submit:()=>contact('submit',id),query:()=>contact('query',id)});
    },
    publish(value: OutputHandle){
      const published=e.sods_ack_publish(owner,key(value))===1;
      if(published)record();
      return published;
    },
    close(){
      active();
      if(word(0)||compiling)throw new Error('cannot close an unresolved acknowledged execution');
      closed=true;
      peer!.close();
      cpu.releaseLearning();
    },
  });
}
