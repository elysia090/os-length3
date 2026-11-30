let instance;
let starting;
async function start() {
  const t = performance.now();
  const wasm = await WebAssembly.instantiateStreaming(fetch('/cozaic.wasm', {cache: 'no-store'}));
  instance = wasm.instance.exports;
  const imports = WebAssembly.Module.imports(wasm.module);
  if (imports.length) throw Error("unexpected host dependency");
  return {readyMs: performance.now() - t, imports};
}
function doCompile(source) {
  const mem = new Uint8Array(instance.memory.buffer);
  const i = instance.compiler_input();
  const t = performance.now();
  mem.set(source, i);
  const size = instance.compiler_run(source.length);
  if (!size) {
    const p = instance.compiler_error(), end = mem.indexOf(0, p);
    return {kind: 'reject', offset: instance.compiler_error_at(), reason: new TextDecoder().decode(mem.subarray(p,end))};
  }
  const out = instance.compiler_output();
  const bytes = mem.slice(out, out + size);
  return {kind: 'artifact', bytes, wallMs: performance.now() - t};
}
self.onmessage = async ({data}) => {
  try {
    if (data.kind !== 'compile' && data.kind !== 'bench') throw Error('unknown Worker request');
    const preparing = !starting;
    const startup = await (starting ??= start());
    let reply;
    if (data.kind === 'bench') {
      const src = new Uint8Array(data.source), groups = data.groups || 32, iters = data.iters || 8;
      const warm = data.warm || 0, samples = [];
      let bytes;
      for (let j = -warm; j < groups; j++) {
        const t = performance.now();
        for (let i = 0; i < iters; i++) {
          const result = doCompile(src);
          if (result.kind !== 'artifact') throw Error(JSON.stringify(result));
          bytes = result.bytes;
        }
        if (j >= 0) samples.push(1000 * (performance.now() - t) / iters);
      }
      reply = {kind:'bench', samples, bytes};
    } else {
      const source = new Uint8Array(data.source);
      reply = doCompile(source);
    }
    if (preparing) reply.startup = startup;
    postMessage(reply, reply.bytes ? [reply.bytes.buffer] : []);
  } catch(e) {
    postMessage({kind:'error', error:String(e)});
  }
};
