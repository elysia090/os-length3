// The package owns this codec; it is not an x86 CPU operation. No host import,
// network fetch or implicit fallback can supply either the data or executable.
export interface PinnedBytes {bytes: Uint8Array; sha256: string}
export const FILE_MEMBER_LIMIT = 64 << 20;

export async function digestBytes(bytes: Uint8Array<ArrayBuffer>): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await crypto.subtle.digest('SHA-256',bytes));
}
const hex = (data: Uint8Array) => Array.from(data,x => x.toString(16).padStart(2,'0')).join('');
export async function verifyBytes(bytes: Uint8Array<ArrayBuffer>, want: string, role: string): Promise<void> {
  if (!/^[a-f0-9]{64}$/.test(want) || hex(await digestBytes(bytes)) !== want) throw new Error('wrong '+role+' digest');
}
export async function ownedInput(input: PinnedBytes, max: number, role: string): Promise<Uint8Array<ArrayBuffer>> {
  if (!(input.bytes instanceof Uint8Array) || !input.bytes.length || input.bytes.length > max) throw new RangeError(role+' outside configured size');
  // Callers may reuse or mutate buffers while WebCrypto or compilation yields.
  const own = Uint8Array.from(input.bytes); await verifyBytes(own,input.sha256,role); return own;
}

interface Decoder {
  memory: WebAssembly.Memory;
  _initialize(): void;
  allocate(n: number): number;
  release(at: number): void;
  decode(src: number, stored: number, dst: number, expected: number): number;
}
export async function openPackCodec(input: PinnedBytes) {
  const bytes=await ownedInput(input,1<<20,'pack codec'), module=await WebAssembly.compile(bytes);
  if (WebAssembly.Module.imports(module).length) throw new Error('pack codec must have no host imports');
  const api=new WebAssembly.Instance(module).exports as unknown as Decoder;
  if (!(api.memory instanceof WebAssembly.Memory) || typeof api._initialize!=='function' || typeof api.allocate!=='function' || typeof api.release!=='function' || typeof api.decode!=='function')
    throw new Error('bad pack codec ABI');
  api._initialize(); // one WASI reactor initialization; this module has no imports
  return (stored: Uint8Array, size: number) => {
    if (!Number.isSafeInteger(size) || size<=0 || size>FILE_MEMBER_LIMIT || !stored.length || stored.length>FILE_MEMBER_LIMIT)
      throw new RangeError('pack member outside configured size');
    let source=0,target=0;
    try {
      source=api.allocate(stored.length); if (!source) throw new RangeError('pack codec allocation failed');
      target=api.allocate(size); if (!target) throw new RangeError('pack codec allocation failed');
      new Uint8Array(api.memory.buffer,source,stored.length).set(stored);
      if (api.decode(source,stored.length,target,size)!==1) throw new Error('zstd output does not match the indexed member');
      // The caller owns the returned file, even after the decoder grows or frees its arena.
      return new Uint8Array(api.memory.buffer,target,size).slice();
    } finally { if(target) api.release(target); if(source) api.release(source); }
  };
}
