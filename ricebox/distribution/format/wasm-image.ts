// Split ordinary WebAssembly binary sections for Ricebox's framed AOT format.
// No ELF decoding, guest CPU implementation or translator-specific code layout.
// See https://webassembly.github.io/spec/core/binary/modules.html
export interface Segment { offset:number; bytes:Uint8Array<ArrayBuffer> }
type Bytes = Uint8Array;
const fail = (reason: string): never => { throw new Error('ricebox: unsupported prepared WebAssembly: '+reason); };
class Input {
  readonly bytes: Bytes; at: number; readonly end: number;
  constructor(bytes:Bytes, at:number, end:number) { this.bytes=bytes; this.at=at; this.end=end; }
  take(n: number): Bytes {
    if (n > this.end-this.at) fail('incomplete section');
    const begin=this.at; this.at+=n; return this.bytes.subarray(begin,this.at);
  }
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
  name(): string { return new TextDecoder().decode(this.take(this.int())); }
}
const leb=(n:number): number[] => n<128?[n]:[(n%128)|128,...leb(Math.floor(n/128))];
type ImportMemory = {flags: number; pages: number};

// The only byte that differs between the two published heads is the shared
// bit on a bounded env.memory import. All other imports keep their exact bytes.
function memoryImport(s:Input): ImportMemory|undefined {
  let memory: ImportMemory|undefined;
  for (let n=s.int();n>0;--n) {
    const mod=s.name(), name=s.name(), kind=s.byte();
    if (kind===0) {s.int(); continue;}
    if (kind===3) {
      if (![0x7f,0x7e,0x7d,0x7c,0x7b,0x70,0x6f].includes(s.byte())) fail('typed global import');
      s.byte(); continue;
    }
    if (kind===4) {s.byte();s.int();continue;}
    if (kind===1) {
      if (![0x70,0x6f].includes(s.byte())) fail('typed table import');
      const flags=s.byte(); if (flags>1) fail('non-wasm32 table import');
      s.int(); if (flags===1) s.int(); continue;
    }
    if (kind!==2 || memory || mod!=='env' || name!=='memory') fail('expected at most one env.memory import');
    const flags=s.at;
    if (s.byte()!==1) fail('env.memory must be unshared wasm32 with a maximum');
    memory={flags,pages:s.int()};s.int();
  }
  if (s.at!==s.end) fail('unknown import layout');
  return memory;
}

/** Split only active constant-offset writes into the initial guest memory.
 * If a data-count section exists, retain zero-length active segments: their
 * indices stay valid for memory.init/data.drop, just as after instantiation. */
export function frameInput(bytes:Bytes, headLimit:number) {
  const magic=[0,97,115,109,1,0,0,0];
  if (magic.some((b,i)=>bytes[i]!==b)) fail('invalid module header');
  const file=new Input(bytes,8,bytes.length);
  const data: {offset:number; bytes:Bytes}[]=[], sectionEnds:number[]=[];
  let memory:ImportMemory|undefined, start=false, count=false;
  let begin=bytes.length, end=bytes.length, dataCount=0;
  while (file.at<file.end) {
    const section=file.at,id=file.byte(), size=file.int(), position=file.at;
    file.take(size);sectionEnds.push(file.at);
    const s=new Input(bytes,position,file.at);
    if (id===2) memory=memoryImport(s);
    if (id===8) start=true;
    if (id===12) count=true;
    if (id!==11) continue;
    begin=section;end=file.at;dataCount=s.int();
    for (let i=0;i<dataCount;++i) {
      const kind=s.int();
      if (kind!==0 && (kind!==2 || s.int()!==0)) fail('only active memory-0 initializers can be detached');
      if (s.byte()!==0x41) fail('only i32.const initializers can be detached');
      const offset=s.int(true);
      if (s.byte()!==0x0b) fail('nonconstant initial offset');
      const value=s.take(s.int());
      // An image valid only for a larger-than-declared host memory is not a
      // portable prepared artifact. Dropping that check would alter behavior.
      if (!memory || offset+value.length>memory.pages*65536) fail('initial data outside the declared imported memory');
      if (value.length) data.push({offset,bytes:value});
    }
    if (s.at!==s.end) fail('trailing initializer');
  }
  if (start && data.length) fail('start function could observe initial data before it is installed');
  const ordered=[...data].sort((a,b)=>a.offset-b.offset);
  if (ordered.some((p,i)=>i>0 && ordered[i-1]!.offset+ordered[i-1]!.bytes.length>p.offset))
    fail('overlapping initial data');
  const first=memory ? memory.flags+1 : 8;
  if (first>headLimit) fail('memory import outside first frame');
  const head=bytes.subarray(0,first),sharedHead=memory ? Uint8Array.from(head) : undefined;
  if (sharedHead && memory) sharedHead[memory.flags]=3;
  const code: Bytes[]=[];
  let from=first;
  for (const to of sectionEnds) {
    if (to<=from) continue;
    if (from!==begin || to!==end) code.push(bytes.subarray(from,to));
    else if (count) {
      const n=leb(dataCount), length=n.length+dataCount*5;
      const prefix=[11,...leb(length),...n],empty=new Uint8Array(prefix.length+dataCount*5);
      empty.set(prefix);
      for (let at=prefix.length;at<empty.length;at+=5) empty.set([0,0x41,0,0xb,0],at);
      code.push(empty);
    }
    from=to;
  }
  return {head,sharedHead,code,segments:data};
}
