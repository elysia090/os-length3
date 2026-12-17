// Input is the producer's owned compiler file, not a borrowed network view.
type CompilerRole = 'support' | 'original-file';

function uint(bytes: Buffer, at: number, limit: number, field: string): [number, number] {
  let value = 0;
  for (let n = 0;; ++n) {
    if (at === limit) throw new Error('truncated compiler Wasm ' + field);
    const octet = bytes[at++]!;
    if (n === 4 && octet > 15) throw new Error('invalid compiler Wasm ' + field);
    value += (octet & 127) * 2 ** (7 * n);
    if (!(octet & 128)) return [value, at];
  }
}

/** Strip optional support metadata, or keep the exact staged Image compiler.
 * Its engine and directory are executable parts of the userspace SDK ABI,
 * even though an ordinary Wasm validator treats them as custom sections. */
export function compilerCode(bytes: Buffer, role: CompilerRole = 'support'): Buffer {
  if (bytes.length < 8 || bytes.readUInt32LE(0) !== 0x6d736100 || bytes.readUInt32LE(4) !== 1)
    throw new Error('invalid compiler Wasm header');
  let cut: Buffer[] | undefined, keepFrom = 0;
  let engine: Buffer | undefined, directory: Buffer | undefined;
  for (let at = 8; at < bytes.length;) {
    const start = at, id = bytes[at++]!;
    const [size, body] = uint(bytes, at, bytes.length, 'section size');
    if (size > bytes.length - body) throw new Error('compiler Wasm section extends past EOF');
    at = body + size;
    if (id !== 0) continue;
    if (role === 'support') {
      (cut ??= []).push(bytes.subarray(keepFrom, start));
      keepFrom = at;
    } else {
      const [length, nameAt] = uint(bytes, body, at, 'custom section name length');
      if (length > at - nameAt) throw new Error('compiler Wasm custom section name extends past its section');
      const dataAt = nameAt + length, name = bytes.toString('utf8', nameAt, dataAt);
      if (name === 'sods.engine') {
        if (engine) throw new Error('compiler Wasm requires exactly one sods.engine section');
        engine = bytes.subarray(dataAt, at);
      } else if (name === 'sods.directory') {
        if (directory) throw new Error('compiler Wasm requires exactly one sods.directory section');
        directory = bytes.subarray(dataAt, at);
      }
    }
  }
  if (!WebAssembly.validate(bytes as BufferSource)) throw new Error('invalid compiler Wasm module');
  if (role === 'original-file') {
    if (!engine) throw new Error('compiler Wasm requires exactly one sods.engine section');
    if (!directory) throw new Error('compiler Wasm requires exactly one sods.directory section');
    if (!WebAssembly.validate(engine as BufferSource)) throw new Error('invalid compiler Wasm sods.engine module');
    let catalog: WebAssembly.Module;
    try { catalog = new WebAssembly.Module(directory as BufferSource); }
    catch (cause) { throw new Error('invalid compiler Wasm sods.directory module', {cause}); }
    if (WebAssembly.Module.imports(catalog).length) throw new Error('compiler Wasm sods.directory must not import');
    return bytes;
  }
  if (!cut) return bytes;
  cut.push(bytes.subarray(keepFrom));
  return Buffer.concat(cut);
}
