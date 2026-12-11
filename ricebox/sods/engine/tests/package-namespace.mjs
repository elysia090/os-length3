// Optional authentic package witness, called by package-profile.py only.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {mkdtempSync,mkdirSync,writeFileSync,readFileSync,rmSync,chmodSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {open,run} from '../../src/index.mjs';

const sha=b=>createHash('sha256').update(b).digest('hex');
const compiler=readFileSync(process.argv[2]), rows=JSON.parse(readFileSync(0,'utf8'));
const grants=rows.map(row=>row.bytes?{...row,bytes:Uint8Array.from(row.bytes)}:row);
const passwd=grants.find(row=>row.path==='/etc/passwd'), expected=Buffer.from(passwd.bytes);
assert.equal(passwd.mode,0o644);assert.equal(expected.length,74);
assert.equal(sha(expected),'5c9c1e08e165816c0bdf4506b586c4012e831b86855e0589e09f08a5998edec7');
const translate=await open(compiler),dir=mkdtempSync(join(tmpdir(),'sods-witness-'));
try {
  // Real native Linux and standalone receive identical types, mode, and file data.
  // The ELF uses only relative paths below the private cwd, never host /etc/passwd.
  for(const row of grants){
    const path=join(dir,row.path.slice(1));
    if(row.bytes){writeFileSync(path,row.bytes);chmodSync(path,row.mode);}
    else if(row.size===undefined){mkdirSync(path,{recursive:true});chmodSync(path,row.mode);}
  }
  const write=(ptr,n)=>`mov $1,%eax;mov $1,%edi;lea ${ptr}(%rip),%rsi;mov $${n},%edx;syscall;cmp $${n},%rax;jne bad`;
  const stat=name=>`mov $4,%eax;lea ${name}(%rip),%rdi;lea record(%rip),%rsi;syscall`;
  const program=`.global _start
.text
_start:
  ${stat('present')};test %rax,%rax;jne bad
  mov $2,%eax;lea present(%rip),%rdi;xor %esi,%esi;syscall;test %rax,%rax;js bad
  mov %eax,%r12d;mov %eax,%edi;xor %eax,%eax;lea content(%rip),%rsi;mov $91,%edx;syscall;cmp $74,%rax;jne bad
  mov %r12d,%edi;xor %eax,%eax;lea content+74(%rip),%rsi;mov $1,%edx;syscall;test %rax,%rax;jne bad
  mov $3,%eax;mov %r12d,%edi;syscall;test %rax,%rax;jne bad
  ${write('record+24',4)}; ${write('record+48',8)}; ${write('content',74)}
  ${stat('absent')};cmp $-2,%rax;jne bad
  mov $37,%edi;jmp done
bad: mov $99,%edi
done: mov $60,%eax;syscall;ud2
.data
present:.asciz "etc/passwd"
absent:.asciz "usr/not-a-granted-file"
.balign 8
record:.zero 144
content:.fill 91,1,0xa5
`;
  const tool=(exe,args,input)=>{const p=spawnSync(exe,args,{cwd:dir,input,timeout:5000});assert.ifError(p.error);assert.equal(p.status,0,p.stderr.toString());};
  tool('as',['--64','-o','w.o','-'],program);tool('ld',['-m','elf_x86_64','--build-id=none','-o','w','w.o']);
  const native=spawnSync(join(dir,'w'),[],{cwd:dir,env:{},timeout:5000});
  assert.ifError(native.error);assert.equal(native.status,37);assert.equal(native.stderr.length,0);
  assert.equal(native.stdout.readUInt32LE(0),0o100644);
  assert.equal(native.stdout.readBigUInt64LE(4),74n);assert.deepEqual(native.stdout.subarray(12),expected);
  const elf=readFileSync(join(dir,'w')),image=translate(elf,{files:grants});
  // Mutating the caller snapshot after translation cannot rewrite either process.
  passwd.bytes.fill(0);
  async function launch(image){const out=[];assert.equal(await run(image,(fd,b)=>{assert.equal(fd,1);out.push(Buffer.from(b));return b.length}),37);assert.deepEqual(Buffer.concat(out),native.stdout);}
  await Promise.all([launch(image),launch(image)]);
  const unknown=translate(elf);let calls=0;
  await assert.rejects(()=>run(unknown,()=>{++calls;return 0}),WebAssembly.RuntimeError);
  assert.equal(calls,0);
  // The same absent path in an explicitly incomplete /usr cannot claim ENOENT.
  const partial=translate(elf,{files:grants.map(g=>g.path==='/usr'?{...g,complete:false}:g)});
  await assert.rejects(()=>run(partial,(_fd,b)=>b.length),WebAssembly.RuntimeError);
  console.log(JSON.stringify({namespace:'/etc/passwd',sha256:sha(expected),mode:'0100644',bytes:74,
    linux:37,wasm:[37,37],closedMissing:-2,partial:'unsupported',noGrant:'unsupported',compiler:sha(compiler)}));
} finally {rmSync(dir,{recursive:true,force:true});}
