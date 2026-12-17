// Transport of WebAssembly code and its owned initial memory writes. This
// does not translate instructions or choose what is authorized to execute.
export interface Segment<Backing extends ArrayBufferLike = ArrayBuffer> {
  offset: number; bytes: Uint8Array<Backing>;
}
type Bytes = Uint8Array;
const fail = (why: string): never => { throw new Error('ricebox: unsupported prepared WebAssembly: '+why); };
export class WasmInput {
  readonly bytes: Bytes; at: number; readonly end: number;
  constructor(bytes: Bytes, at: number, end: number) { this.bytes=bytes; this.at=at; this.end=end; }
  skip(n: number): void { if (n>this.end-this.at) fail('incomplete section'); this.at+=n; }
  take(n: number): Bytes { const begin=this.at; this.skip(n); return this.bytes.subarray(begin,this.at); }
  byte(): number { if (this.at===this.end) return fail('incomplete section'); return this.bytes[this.at++]!; }
  int(signed=false): number {
    let result=0;
    for (let shift=0;shift<35;shift+=7) {
      const b=this.byte(); result|=(b&127)<<shift;
      if (!(b&128)) {
        if (signed && shift<28 && (b&64)) result|=(-1)<<(shift+7);
        return result>>>0;
      }
    }
    return fail('non-i32 integer');
  }
  skipInteger(max: number): void {
    for (let i=0;i<max;++i) if (this.byte()<128) return;
    fail('non-LEB integer');
  }
}

interface Section {id: number; start: number; body: number; end: number}
export function wasmSections(bytes: Bytes): Section[] {
  const magic=[0,97,115,109,1,0,0,0];
  if (magic.some((b,i)=>bytes[i]!==b)) fail('invalid module header');
  const file=new WasmInput(bytes,8,bytes.length), sections:Section[]=[];
  while (file.at<file.end) {
    const start=file.at,id=file.byte(),length=file.int(),body=file.at;
    file.skip(length); sections.push({id,start,body,end:file.at});
  }
  return sections;
}

export interface MemoryImport {flags: number; pages: number}
export function memoryImports(s: WasmInput, policy: 'published' | 'kernel'): MemoryImport[] {
  const memories:MemoryImport[]=[];
  const published=policy==='published', text=published?new TextDecoder():undefined;
  const name=(): string => {
    if (text) return text.decode(s.take(s.int()));
    s.skip(s.int()); return '';
  };
  const ref=(table: boolean): void => {
    const t=s.byte();
    if (!published) { if (t===0x63 || t===0x64) s.skipInteger(5); return; }
    if (table ? t!==0x70 && t!==0x6f : ![0x7f,0x7e,0x7d,0x7c,0x7b,0x70,0x6f].includes(t))
      fail(table?'typed table import':'typed global import');
  };
  for (let n=s.int();n>0;--n) {
    const module=name(), field=name(), kind=s.byte();
    if (kind===0) {s.int();continue;}
    if (kind===3) {ref(false);s.byte();continue;}
    if (kind===4) {s.byte();s.int();continue;}
    if (kind===1) {
      ref(true);const flags=s.byte();
      if (published && flags>1) fail('non-wasm32 table import');
      s.skipInteger(flags&4?10:5); if (flags&1) s.skipInteger(flags&4?10:5);
      continue;
    }
    if (kind!==2) fail('unknown import layout');
    const flags=s.at, mode=s.byte();
    if (published) {
      if (memories.length || module!=='env' || field!=='memory')
        fail('expected at most one env.memory import');
      if (mode!==1) fail('env.memory must be unshared wasm32 with a maximum');
      memories.push({flags,pages:s.int()});s.int();
    } else {
      if (!(mode&1)) throw new Error('a shared memory needs a maximum');
      const wide=mode&4?10:5;
      s.skipInteger(wide);s.skipInteger(wide);
      memories.push({flags,pages:0});
    }
  }
  if (s.at!==s.end) fail('unknown import layout');
  return memories;
}

export interface Initializers {count: number; segments: Segment<ArrayBufferLike>[]}
export function initializers(s: WasmInput, policy: 'published' | 'kernel', imported?: MemoryImport): Initializers | null {
  const count=s.int(),segments:Initializers['segments']=[],published=policy==='published';
  const opaque=(why: string): null => published ? fail(why) : null;
  for (let i=0;i<count;++i) {
    const mode=s.int();
    if (mode!==0 && (!published || mode!==2 || s.int()!==0))
      return opaque('only active memory-0 initializers can be detached');
    if (s.byte()!==0x41) return opaque('only i32.const initializers can be detached');
    const offset=s.int(true);
    if (s.byte()!==0x0b) return opaque('nonconstant initial offset');
    const bytes=s.take(s.int());
    if (published && (!imported || offset+bytes.length>imported.pages*65536))
      fail('initial data outside the declared imported memory');
    if (!published || bytes.length) segments.push({offset,bytes});
  }
  if (s.at!==s.end) return opaque('trailing initializer');
  return {count,segments};
}

const leb=(n:number): number[] => n<128?[n]:[(n%128)|128,...leb(Math.floor(n/128))];
function emptyData(count: number): Bytes {
  const n=leb(count),length=n.length+count*5,prefix=[11,...leb(length),...n];
  const empty=new Uint8Array(prefix.length+count*5);
  empty.set(prefix);
  for (let at=prefix.length;at<empty.length;at+=5) empty.set([0,0x41,0,0xb,0],at);
  return empty;
}

/** Preserve exact section bytes except the detached writes. Data-count
 * keeps its indices; active segments are logically dropped after instantiation. */
export function imageCode(bytes: Bytes, sections: readonly Section[], first: number, detached: Initializers | null): Bytes[] {
  const code: Bytes[]=[];
  const keepIndices=detached && sections.some(section=>section.id===12);
  let from=first;
  for (const {id,end} of sections) {
    if (end<=from) continue;
    if (id!==11 || !detached) code.push(bytes.subarray(from,end));
    else if (keepIndices) code.push(emptyData(detached.count));
    from=end;
  }
  return code;
}

export function joinImage(head: Bytes, code: readonly Bytes[]): Uint8Array<ArrayBuffer> {
  const wasm=new Uint8Array(head.byteLength+code.reduce((n,p)=>n+p.byteLength,0));
  wasm.set(head);
  let at=head.byteLength;
  for (const p of code) {wasm.set(p,at);at+=p.byteLength;}
  return wasm;
}

export function ownInitializers(segments: readonly Segment<ArrayBufferLike>[]): Segment[] {
  return segments.map(({offset,bytes})=>({offset,bytes:Uint8Array.from(bytes)}));
}

/** The kernel installs detached writes in original order under its exec
 * transaction. Opaque initialization stays in the module, including any
 * data-count section it needs. External memory need not have a maximum
 * unless this caller chooses shared execution. */
export function prepareKernelImage(bytes: Bytes, {shared=false}: {shared?: boolean} = {}) {
  const sections=wasmSections(bytes);
  const data=sections.find(s=>s.id===11), binding=shared?sections.find(s=>s.id===2):undefined;
  const imports=binding?memoryImports(new WasmInput(bytes,binding.body,binding.end),'kernel'):[];
  const found=data?initializers(new WasmInput(bytes,data.body,data.end),'kernel'):null;
  const wasm=joinImage(bytes.subarray(0,8),imageCode(bytes,sections,8,found));
  for (const {flags} of imports) wasm[flags]=wasm[flags]!|2;
  return {wasm,segments:found?ownInitializers(found.segments):null};
}
