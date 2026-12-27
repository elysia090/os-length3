// Independent test instrumentation. Count actual V8 operations; every call
// forwards to the original built-in. Never supply code, a module, a function
// or an OS result in place of the running engine.
export async function countPhysical(run) {
  const oldCompile=WebAssembly.compile, OldModule=WebAssembly.Module, oldImports=WebAssembly.Module.imports, OldInstance=WebAssembly.Instance, oldSet=WebAssembly.Table.prototype.set;
  const n={compilations:0,reflections:0,instances:0,links:0};
  try {
    WebAssembly.compile=function(...args){++n.compilations;return Reflect.apply(oldCompile,this,args);};
    WebAssembly.Module=new Proxy(OldModule,{construct(target,args,newTarget){if(args[0] instanceof Uint8Array)++n.compilations;return Reflect.construct(target,args,newTarget);}});
    WebAssembly.Module.imports=function(...args){++n.reflections;return Reflect.apply(oldImports,this,args);};
    WebAssembly.Instance=new Proxy(OldInstance,{construct(target,args,newTarget){++n.instances;return Reflect.construct(target,args,newTarget);}});
    WebAssembly.Table.prototype.set=function(slot,fn){if(typeof fn==='function')++n.links;return oldSet.call(this,slot,fn);};
    return await run(()=>({...n}));
  }finally{
    WebAssembly.compile=oldCompile;WebAssembly.Module=OldModule;WebAssembly.Module.imports=oldImports;WebAssembly.Instance=OldInstance;WebAssembly.Table.prototype.set=oldSet;
  }
}
