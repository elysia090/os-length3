import type {CapturedInputs, InputFile, ProcessInput} from './contracts.ts';

/** Capture what each public launch owns before module preparation yields.
 * The vectors themselves are selected now; their elements are read on entry.
 * Only the 16 replay bytes need an early copy. */
export function captureInputs({ argv = ["sods"], env = [], randomBytes }: ProcessInput = {}): CapturedInputs {
  if (!Array.isArray(argv) || !Array.isArray(env)) throw new TypeError("argv and env must be arrays");
  // Snapshot explicit replay bytes before yielding; never cache a production seed.
  if (randomBytes !== undefined) {
    if (!(randomBytes instanceof Uint8Array) || randomBytes.byteLength !== 16)
      throw new TypeError("process entropy must be exactly 16 bytes");
    randomBytes = new Uint8Array(randomBytes);
  } else {
    const provider = globalThis.crypto;
    if (typeof provider?.getRandomValues !== "function")
      throw new Error("secure process entropy unavailable");
    randomBytes = provider.getRandomValues(new Uint8Array(16));
  }
  return {argv, env, randomBytes};
}

/** Encode the public input record. Rust owns admission and filesystem policy. */
function integer(value: number, name: string, maximum=0xffffffff) {
  if (!Number.isSafeInteger(value) || value<0 || value>maximum) throw new RangeError(`invalid ${name}`);
  return value;
}
function owned(value: Uint8Array) {
  if (!(value instanceof Uint8Array) || (typeof SharedArrayBuffer!=='undefined' && value.buffer instanceof SharedArrayBuffer))
    throw new TypeError('expected attached non-shared input bytes');
  return value.slice();
}
export function namespaceInput(files: InputFile[] = []) {
  if (!Array.isArray(files) || files.length>1024) throw new RangeError('invalid input namespace');
  const entries=files.map((file: InputFile)=> {
    if (!file || typeof file.path!=='string') throw new TypeError('input path must be text');
    const path=new TextEncoder().encode(file.path);
    const bytes=file.bytes===undefined?undefined:owned(file.bytes);
    if (file.program!==undefined && typeof file.program!=='boolean') throw new TypeError('program must be boolean');
    if (file.program && bytes) throw new TypeError('a name of the program has no bytes of its own');
    const regular=bytes!==undefined || file.size!==undefined || file.program===true;
    const size=file.size===undefined?(bytes?.length??0):integer(file.size,'file size',Number.MAX_SAFE_INTEGER);
    const mode=integer(file.mode??(regular&&!file.program?0o644:0o755),'file mode',0o7777);
    const uid=integer(file.uid??65534,'uid'),gid=integer(file.gid??65534,'gid');
    if (file.complete!==undefined && typeof file.complete!=='boolean') throw new TypeError('complete must be boolean');
    return {path,bytes,size,mode:mode|(regular?0o100000:0o40000),uid,gid,complete:file.complete===true||file.program===true};
  });
  const length=4+entries.reduce((n,e)=>n+32+e.path.length+(e.bytes?.length??0),0);
  if (length>64*1024*1024) throw new RangeError('program input capacity');
  const out=new Uint8Array(length), view=new DataView(out.buffer);
  view.setUint32(0,entries.length,true);
  let at=4;
  for (const e of entries) {
    for (const value of [e.path.length,e.mode,e.uid,e.gid]) {view.setUint32(at,value,true);at+=4;}
    view.setBigUint64(at,BigInt(e.size),true);at+=8;
    view.setUint32(at,e.bytes?.length??0xffffffff,true);at+=4;
    view.setUint32(at,e.complete?1:0,true);at+=4;
    out.set(e.path,at);at+=e.path.length;
    if (e.bytes) {out.set(e.bytes,at);at+=e.bytes.length;}
  }
  return out;
}
