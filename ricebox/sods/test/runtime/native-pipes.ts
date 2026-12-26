import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {translate,type Fixture} from "./native-oracle.ts";
import {run} from "../../src/sdk/index.ts";

const python=`import sys,subprocess,resource
resource.setrlimit(resource.RLIMIT_NOFILE,(64,64))
p=subprocess.run(sys.argv[2:],input=b'',stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=sys.argv[1]=='session')
sys.stdout.buffer.write(p.stdout);sys.stderr.buffer.write(p.stderr);sys.exit(p.returncode)`;
interface NativeOptions {argv?: readonly string[]; newSession?: boolean}
export function native(f: Fixture,{argv=[],newSession=false}: NativeOptions={}) {
  const n=spawnSync("python3",["-c",python,newSession?"session":"existing",f.file,...argv],{timeout:2000});assert.ifError(n.error);assert.equal(n.signal,null);return n;
}
export async function pipes(f: Fixture) {
  const n=native(f),out: [Buffer[],Buffer[]]=[[],[]],calls: [1|2,Buffer][]=[];assert.equal(n.status,37);
  assert.equal(await run(translate(f.elf),(channel,data)=>{
    assert.ok(channel===1||channel===2);const v=Buffer.from(data);out[channel-1].push(v);calls.push([channel,v]);return v.length;
  }),37);
  assert.deepEqual(Buffer.concat(out[0]),n.stdout);assert.deepEqual(Buffer.concat(out[1]),n.stderr);
  return {out:[n.stdout,n.stderr] as const,calls};
}
