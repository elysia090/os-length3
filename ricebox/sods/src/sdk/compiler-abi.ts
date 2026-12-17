// Shared by the package producer and the public mapped consumer: a compiler
// lacking a required operation must be refused before any process is started.
const functions=['output','mappedCapacity','mappedProof','mappedBlock','mappedCore','mappedStrings','mappedFp64','mappedFpFlags'];
export function requireMappedCompiler(module: WebAssembly.Module) {
  if(WebAssembly.Module.imports(module).length)throw new TypeError('Incompatible Sods mapped compiler: expected a freestanding module');
  const exports=new Map(WebAssembly.Module.exports(module).map(({name,kind})=>[name,kind]));
  if(exports.get('memory')!=='memory')throw new TypeError('Incompatible Sods mapped compiler: missing memory export "memory"');
  for(const name of functions)if(exports.get(name)!=='function')
    throw new TypeError('Incompatible Sods mapped compiler: missing function export "'+name+'"');
}
