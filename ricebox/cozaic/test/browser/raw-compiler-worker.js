let instance, memory, input, output;
let starting;
async function start() {
  const t = performance.now();
  const wasm = await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm', {cache: 'no-store'}));
  const imports = WebAssembly.Module.imports(wasm.module);
  if (imports.length) throw Error("unexpected host dependency");
  instance = wasm.instance.exports;
  memory = new Uint8Array(instance.memory.buffer);
  input = instance.compiler_input();
  output = instance.compiler_output();
  return {readyMs: performance.now() - t, imports};
}
function compile(source) {
  memory.set(source, input);
  return instance.compiler_run(source.length);
}
function rejected() {
  const p = instance.compiler_error(), end = memory.indexOf(0, p);
  return {kind:'reject', offset:instance.compiler_error_at(),
    reason:new TextDecoder().decode(memory.subarray(p,end))};
}
self.onmessage = async ({data}) => {
  try {
    if (data.kind !== 'compile' && data.kind !== 'bench') throw Error('unknown Worker request');
    const preparing = !starting;
    const startup = await (starting ??= start());
    const source = new Uint8Array(data.source);
    let reply;
    if (data.kind === 'bench') {
      const groups = data.groups || 32, iters = data.iters || 8;
      const warm = data.warm || 0, samples = [];
      const size = compile(source);
      if (!size) throw Error(JSON.stringify(rejected()));
      // The native resident runner also copies every object into one owned
      // buffer. Only the last copy in a benchmark request leaves the Worker.
      const bytes = new Uint8Array(size);
      const artifact = memory.subarray(output, output + size);
      for (let j = -warm; j < groups; j++) {
        const t = performance.now();
        for (let i = 0; i < iters; i++) {
          const written = compile(source);
          if (!written) throw Error(JSON.stringify(rejected()));
          if (written !== size) throw Error('object size changed within benchmark request');
          bytes.set(artifact);
        }
        if (j >= 0) samples.push(1000 * (performance.now() - t) / iters);
      }
      reply = {kind:'bench', samples, bytes};
    } else {
      const t = performance.now();
      const size = compile(source);
      if (size) {
        const bytes = memory.slice(output, output + size);
        reply = {kind:'artifact', bytes, wallMs:performance.now() - t};
      } else reply = rejected();
    }
    if (preparing) reply.startup = startup;
    postMessage(reply, reply.bytes ? [reply.bytes.buffer] : []);
  } catch(e) {
    postMessage({kind:'error', error:String(e)});
  }
};
