/** Browser and Node use the same two functions. This adapter moves bytes;
 * neither x86 instruction selection nor guest system calls live here. */
export async function open(translatorBytes) {
  const { instance } = await WebAssembly.instantiate(translatorBytes, {});
  const wasm = instance.exports;
  return (elf) => {
    if (!(elf instanceof Uint8Array)) throw new TypeError("ELF bytes required");
    const start = wasm.input(elf.length);
    if (!start) throw new RangeError("ELF exceeds input profile");
    new Uint8Array(wasm.memory.buffer, start, elf.length).set(elf);
    const size = wasm.translate(elf.length);
    if (!size) throw new RangeError("unsupported ELF or translation limit");
    return {
      bytes: new Uint8Array(wasm.memory.buffer, wasm.output(), size).slice(),
      decoded: wasm.decoded(),
      emitted: wasm.emitted(),
      blocks: wasm.blocks(),
      chunks: wasm.chunks(),
      indexPages: wasm.indexPages(),
      pageTables: wasm.pageTables(),
      indexScratch: wasm.indexScratch(),
      indexReserved: wasm.indexReserved(),
      segmentSearches: wasm.segmentSearches(),
    };
  };
}

export async function run(programBytes, write) {
  if (typeof write !== "function") throw new TypeError("an output transport is required");
  let memory;
  const { instance } = await WebAssembly.instantiate(programBytes, { io: {
    write(fd, offset, size) {
      const bytes = new Uint8Array(memory.buffer, offset >>> 0, size >>> 0);
      return write(fd, bytes);
    },
  } });
  memory = instance.exports.memory;
  return instance.exports.run();
}
