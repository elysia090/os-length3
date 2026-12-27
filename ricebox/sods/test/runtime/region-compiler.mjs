/**
 * Generated regions compile through `new WebAssembly.Module(view)`. Put
 * `replace` in the place of that constructor for them alone: it gets the
 * exact bytes, and may answer with a promise, for which the engine waits.
 * Returns what puts the constructor back.
 */
export function interceptRegions(replace) {
  const Module = WebAssembly.Module;
  // The engine's other modules export no `run` over its own imports.
  const region = module => Module.exports(module).some(e => e.name === 'run')
    && Module.imports(module).every(i => i.module === 'engine');
  WebAssembly.Module = new Proxy(Module, {construct(target, args) {
    const module = Reflect.construct(target, args);
    return region(module) ? replace(args[0]) : module;
  }});
  return () => { WebAssembly.Module = Module; };
}

/** The same for one test, with the calls counted. */
export function mockRegions(t, replace = bytes => WebAssembly.compile(bytes)) {
  const spy = t.mock.fn(replace), restore = interceptRegions(spy);
  t.after(restore);
  return {callCount: () => spy.mock.callCount(), restore};
}
