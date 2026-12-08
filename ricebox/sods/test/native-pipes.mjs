import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {translate} from "./native-oracle.mjs";
import {run} from "../src/index.mjs";

const python=`import sys,subprocess,resource
resource.setrlimit(resource.RLIMIT_NOFILE,(64,64))
p=subprocess.run([sys.argv[1]],input=b'',stdout=subprocess.PIPE,stderr=subprocess.PIPE)
sys.stdout.buffer.write(p.stdout);sys.stderr.buffer.write(p.stderr);sys.exit(p.returncode)`;
export function native(f) {
  const n=spawnSync("python3",["-c",python,f.file],{timeout:2000});assert.ifError(n.error);assert.equal(n.signal,null);return n;
}
export async function pipes(f) {
  const n=native(f),out=[[],[]],calls=[];assert.equal(n.status,37);
  assert.equal(await run(translate(f.elf),(channel,data)=>{
    assert.ok(channel===1||channel===2);const v=Buffer.from(data);out[channel-1].push(v);calls.push([channel,v]);return v.length;
  }),37);
  assert.deepEqual(Buffer.concat(out[0]),n.stdout);assert.deepEqual(Buffer.concat(out[1]),n.stderr);
  return {out:[n.stdout,n.stderr],calls};
}
