// Optional Ricebox 0.0.1 witness. No binary is downloaded, substituted, or
// patched. The packaging entry point supplies its digest-checked executable.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash,randomBytes} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {dirname,basename,join} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {open,run} from '../../src/index.mjs';

const BUSYBOX='5b10f1705ad5250b74aa56548d72263db52c9737061db005c8186c8c295e4d63';
const BASH='b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f';
const sha=bytes=>createHash('sha256').update(bytes).digest('hex');
export function checkEvents(events,expected) {
  // A pipe need not preserve callback boundaries inside one channel run.
  const actual=[];
  for(const [fd,data] of events) {
    assert.ok(fd===1||fd===2);
    if(!data.length)continue;
    const last=actual.at(-1);
    if(last?.[0]===fd)last[1].push(...data);else actual.push([fd,Array.from(data)]);
  }
  assert.deepEqual(actual,expected);
}
export async function packageShell(compiler,file,nonce=randomBytes(12).toString('hex'),manifest) {
  assert.equal(process.platform,'linux');assert.equal(process.arch,'x64');
  const elf=readFileSync(file),name=basename(file),pin=({bash:BASH,busybox:BUSYBOX})[name];
  assert.ok(pin);assert.equal(sha(elf),pin);
  const rows=manifest?JSON.parse(readFileSync(manifest,'utf8')):[];
  if(name==='bash')assert.ok(manifest,'Bash requires its pinned namespace');
  const files=rows.map(r=>r.bytes?{...r,bytes:Uint8Array.from(r.bytes)}:r);
  assert.match(nonce,/^[0-9a-f]{24}$/);
  const script=`printf '%s\\n' "$1"; printf 'err:%s\\n' "$1" >&2; printf 'post:%s\\n' "$1"; exit 37`;
  const argv=name==='bash'?['bash','--noprofile','--norc','-c',script,'sh',nonce]:['busybox','sh','-c',script,'sh',nonce];
  const expected=[[1,nonce+'\n'],[2,'err:'+nonce+'\n'],[1,'post:'+nonce+'\n']].map(([fd,s])=>[fd,[...Buffer.from(s)]]);
  const native=manifest?spawnSync('python3',[fileURLToPath(new URL('../package-native.py',import.meta.url)),join(dirname(manifest),'guest'),...argv],
    {env:{},detached:true,timeout:5000,killSignal:'SIGKILL'}):spawnSync(file,argv.slice(1),{argv0:argv[0],env:{},detached:true,timeout:3000,killSignal:'SIGKILL'});
  assert.ifError(native.error);assert.equal(native.status,37,native.stderr.toString());assert.equal(native.signal,null);
  assert.deepEqual([...native.stdout],expected[0][1].concat(expected[2][1]));assert.deepEqual([...native.stderr],expected[1][1]);
  const image=(await open(compiler))(elf,{files}),events=[];
  const status=await run(image,(fd,b)=>{events.push([fd,[...b]]);return b.length;},{argv,env:[]});
  assert.equal(status,37);checkEvents(events,expected);
  return {elf,name,rows,argv,expected,receipt:{nonce,[name]:pin,grants:sha(JSON.stringify(rows)),linux:native.status,node:status,stdout:native.stdout.length,stderr:native.stderr.length,
    channels:expected.map(([fd,b])=>[fd,b.length]),compiler:createHash('sha256').update(compiler).digest('hex')}};
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href) {
  const [file,wasm,nonce,manifest]=process.argv.slice(2);const p=await packageShell(readFileSync(wasm),file,nonce,manifest);
  console.log(JSON.stringify(p.receipt));
}
