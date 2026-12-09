// Input is the producer's owned compiler file, not a borrowed network view.
// With no custom sections an already stripped release is returned *by identity*.
export function compilerCode(bytes: Buffer): Buffer {
  if (bytes.length<8 || bytes.readUInt32LE(0)!==0x6d736100 || bytes.readUInt32LE(4)!==1)
    throw new Error('invalid compiler Wasm header');
  let cut: Buffer[] | undefined, keepFrom=0;
  for (let at=8; at<bytes.length;) {
    const start=at, id=bytes[at++]!;
    let size=0;
    for(let n=0;;++n){
      if(at===bytes.length)throw new Error('truncated compiler Wasm section size');
      const octet=bytes[at++]!;
      if(n===4 && octet>15)throw new Error('invalid compiler Wasm section size');
      size+=(octet&127)*2**(7*n);
      if(!(octet&128))break;
    }
    if(size>bytes.length-at)throw new Error('compiler Wasm section extends past EOF');
    at+=size;
    if(id===0){
      (cut??=[]).push(bytes.subarray(keepFrom,start));
      keepFrom=at;
    }
  }
  // Validate names, section order and normal Wasm code as before using it.
  // The published output is a copy only when metadata was actually removed.
  if(!WebAssembly.validate(bytes as BufferSource)) throw new Error('invalid compiler Wasm module');
  if(!cut)return bytes;
  cut.push(bytes.subarray(keepFrom));return Buffer.concat(cut);
}
