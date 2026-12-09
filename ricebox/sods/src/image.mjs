// Only names belong to the shared code slot; each process supplies its own globals.
function importedLaneNames(module) {
  const names = [];
  for (const item of WebAssembly.Module.imports(module)) {
    if (item.module === "lanes") names.push(item.name);
  }
  return Object.freeze(names);
}

// Only a dedicated Worker may compile a short emitted leaf inline. At a
// burst boundary, start an ordinary compile (which snapshots the Wasm arena)
// before giving the Worker an actual task turn for Stop and other messages.
const dedicated = typeof DedicatedWorkerGlobalScope !== "undefined" &&
  globalThis instanceof DedicatedWorkerGlobalScope;
// A prioritized continuation can immediately win again when a template is
// already compiled. Queue a normal Worker message in that case instead.
function ordinaryTask() {
  return new Promise(resolve => {
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => {
      port1.close();
      port2.close();
      resolve();
    };
    port2.postMessage(null);
  });
}

function fragmentCompiler() {
  let remaining = 64;
  return async (bytes, reused) => {
    if (!dedicated || (!reused && bytes.length > 4096)) return reused ?? WebAssembly.compile(bytes);
    if (remaining > 0) {
      --remaining;
      return reused ?? new WebAssembly.Module(bytes);
    }
    remaining = 64;
    const turn = reused ? ordinaryTask()
      : globalThis.scheduler?.yield?.() ?? new Promise(resolve => setTimeout(resolve, 0));
    const [module] = await Promise.all([reused ?? WebAssembly.compile(bytes), turn]);
    return module;
  };
}

/** Code belongs to an immutable ELF and bias. Memory, instantiated functions
 * and writable register lanes belong to a single process. JS only compiles
 * Wasm and connects its typed imports; the code lookup itself is Wasm. */
export class Image {
  #bytes;
  #root;
  #compiler;
  #profile;
  #modules = new Map();
  #templates = [];
  #requests = 0;
  #compiled = 0;
  #links = 0;

  constructor(bytes, compiler, counters, profile) {
    this.#profile = profile;
    this.#bytes = bytes;
    this.#compiler = compiler;
    Object.assign(this, counters);
    Object.defineProperty(this, "bytes", { enumerable: true, get: () => this.#bytes.slice() });
    Object.freeze(this);
  }

  get profile() { return this.#profile; }

  module() { return this.#root ??= WebAssembly.compile(this.#bytes); }

  get work() {
    const cc = this.#compiler;
    return {
      requests: this.#requests, units: cc?.linkedUnits() ?? 0,
      decoded: cc?.newDecoded() ?? 0, emitted: cc?.newEmitted() ?? 0,
      compiled: this.#compiled, links: this.#links,
    };
  }

  #code(pc, compile) {
    const cc = this.#compiler;
    const size = (cc.extendShared ?? cc.extend)(pc), slot = cc.slot();
    if (!slot) throw new RangeError("requested entry exceeds the executable translation profile");
    let code = this.#modules.get(slot);
    if (!code) {
      const key = cc.templateKey?.() ?? 0, reused = key ? this.#templates[key] : null;
      if (!size && !reused) throw new Error("missing translation for a bound code slot");
      // A shape caches code, not a process. Its target PCs live in this
      // image's site records; the slot selecting them belongs to each process.
      const bytes = size ? new Uint8Array(cc.memory.buffer, cc.output(), size) : null;
      const module = reused ? compile(null,reused) : compile(bytes,null).then(result => { ++this.#compiled; return result; });

      if (key&&!reused) this.#templates[key]=module;
      const marker = cc.additionalBinding();
      code = {slots: marker ? [slot,marker] : [slot], module, key, laneNames: key ? [] : null};
      this.#modules.set(slot, code);
    }
    return code;
  }

  connect(api) {
    if (!this.#compiler) return null;
    let connected = false;
    const lanes = Object.create(null);
    const compile = fragmentCompiler();
    // Per process: never share mutable registers or an instantiated function
    // across owners, even if two owners run the exact same cached Image.
    const bodies=[], site={memory:this.#compiler.memory,slot:api.activeSlot};

    return async () => {
      ++this.#requests;
      if (!connected) {
        api.bindings.set(0, this.#compiler.binding);
        connected = true;
      }
      const code = this.#code(api.requestedPC.value, compile);
      const module = await code.module;
      // A lane is a Wasm i64 global. Reuse the root's lane if it exists;
      // otherwise allocate it once for this process, only if code needs it.
      const names = code.laneNames ??= importedLaneNames(module);
      for (const name of names) {
        if (!(name in lanes))
          lanes[name] = api[name] ?? new WebAssembly.Global({value:"i64", mutable:true}, 0n);
      }
      let fragment=code.key ? bodies[code.key] : null;
      if (!fragment) {
        fragment=await WebAssembly.instantiate(module,code.key ? {cpu:api, lanes, site} : {cpu:api, lanes});
        if(code.key) bodies[code.key]=fragment;
      }
      if(code.key) api.activeSlot.value=code.slots[0];
      const needed = Math.max(...code.slots) + 1;
      if (api.bindings.length < needed) api.bindings.grow(needed - api.bindings.length);
      for (const slot of code.slots) api.bindings.set(slot, fragment.exports.entry);
      ++this.#links;
      // Start only the requested body. The preceding CALL/RET has retired.
      return fragment.exports.entry();
    };
  }
}
