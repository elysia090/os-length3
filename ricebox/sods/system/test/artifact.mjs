import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {setTimeout as delay} from 'node:timers/promises';
import {openArtifact} from '../artifact.mjs';
import {releaseChunkBytes as chunkBytes} from '../release.mjs';

const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const describe = (name, bytes) => ({
  file: name + '.object', bytes: bytes.length, sha256: sha(bytes), chunkBytes,
  chunks: Array.from({length: Math.ceil(bytes.length / chunkBytes)},
    (_, index) => sha(bytes.subarray(index * chunkBytes, (index + 1) * chunkBytes))),
});
const contents = Object.fromEntries(Object.entries({kernel:4096, initramfs:1, vm:2*chunkBytes+7,
  compiler:17*chunkBytes+19}).map(([name, size]) => [
  name, Uint8Array.from({length:size}, (_, i) => (i + Math.floor(i / chunkBytes)) & 255),
]));
const manifest = new TextEncoder().encode(JSON.stringify({
  format:'linux-release-v1', cpu:'x86-64-v2', ramBytes:67108864, command:'',
  objects:{system:null, ...Object.fromEntries(Object.entries(contents).map(([name, bytes])=>[name,describe(name,bytes)]))},
}));
const url='https://example.invalid/release.json', originalFetch=globalThis.fetch;
let throttle=0, live=0, peak=0, requests=[], corrupt=false, wrongRange=false;
globalThis.fetch=async (url, {headers, signal}={}) => {
  if (!headers) return new Response(manifest, {headers:{'Content-Length':String(manifest.length)}});
  const name = new URL(url).pathname.slice(1,-7);
  const [start,end]=headers.Range.match(/^bytes=(\d+)-(\d+)$/).slice(1).map(Number);
  const object=contents[name], bytes=object.slice(start,end+1);
  requests.push([name,start,end]);peak=Math.max(peak,++live);
  try {
    if(throttle)await delay(throttle,undefined,{signal});
    if(corrupt)bytes[0]^=1;
    return new Response(bytes,{status:206,headers:{'Content-Range':`bytes ${start}-${end}/${object.length+(wrongRange?1:0)}`}});
  } finally { --live; }
};

try {
  const load=()=>openArtifact(url,sha(manifest));
  const a=await load();
  // Overlapping readers share an in-flight chunk even before authentication
  // completes; each caller still receives its own output buffer.
  throttle=15;
  const [first,overlap]=await Promise.all([a.read('vm',0,chunkBytes+15),a.read('vm',chunkBytes-1,10)]);
  assert.deepEqual(first,contents.vm.subarray(0,chunkBytes+15));
  assert.deepEqual(overlap,contents.vm.subarray(chunkBytes-1,chunkBytes+9));
  first[chunkBytes-1]^=1;assert.equal(overlap[0],255);
  assert.equal(requests.length,2);
  a.close();
  await assert.rejects(a.read('vm',0,1),/artifact closed/);

  requests=[];peak=0;
  const b=await load();
  const [vm,compiler]=await Promise.all(['vm','compiler'].map(name=>b.read(name,0,contents[name].length)));
  assert.deepEqual(vm,contents.vm);assert.deepEqual(compiler,contents.compiler);
  assert.equal(requests.length,21);assert.equal(peak,4);

  b.close();

  const c=await load();
  wrongRange=true;await assert.rejects(c.read('vm',0,1),/extent unavailable/);wrongRange=false;
  corrupt=true;await assert.rejects(c.read('vm',0,1),/extent identity mismatch/);corrupt=false;
  const before=requests.length;
  assert.equal((await c.read('vm',0,1))[0],0);assert.equal(requests.length,before+1);
  c.close();

  requests=[];
  const closing=await load();
  const pending=closing.read('compiler',0,contents.compiler.length);
  closing.close();
  await assert.rejects(pending,/artifact closed/);
  assert.equal(requests.length,2,'close stops the next fetch window');
} finally { globalThis.fetch=originalFetch; }
