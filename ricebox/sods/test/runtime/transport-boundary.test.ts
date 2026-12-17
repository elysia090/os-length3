import assert from 'node:assert/strict';
import {test} from 'node:test';
import {open,run} from '../../src/sdk/index.ts';
import {readCompiler,assemble} from './support.ts';
const translate=await open(await readCompiler());
test('host output type, range and thrown errors retain distinct public outcomes',async()=>{
  const f=await assemble(`mov $1,%eax;mov $1,%edi;lea text(%rip),%rsi;mov $16,%edx;syscall
mov $60,%eax;mov $37,%edi;syscall
.section .rodata
text:.ascii "0123456789abcdef"`);
  assert.equal(f.native.status,37);const image=translate(f.bytes);
  for(const value of [undefined,null,'16',1n,1.5,NaN,Infinity,Promise.resolve(16)]){
    // Exercise JavaScript inputs the typed SDK signature intentionally rejects.
    const pending: unknown = Reflect.apply(run, undefined, [image, () => value]);
    assert(pending instanceof Promise);
    await assert.rejects(pending,TypeError);
  }
  for(const value of [17,2147483648,-2147483649,Number.MAX_SAFE_INTEGER+1])await assert.rejects(run(image,()=>value),RangeError);
  const error=new Error('host sink stopped');await assert.rejects(run(image,()=>{throw error;}),e=>e===error);
  assert.equal(await run(image,(_fd,b)=>b.length),37);
});
test('unbound standard input refuses without invented EOF; declared input can own fd0',async()=>{
  for(const count of [0,1]){
    const f=await assemble(`xor %eax,%eax;xor %edi,%edi;lea cell(%rip),%rsi;mov $${count},%edx;syscall
mov $60,%eax;mov $37,%edi;syscall
.data
cell:.byte 0`,false,false);
    const image=translate(f.bytes);
    for(const input of [image,image.bytes,await image.module()])await assert.rejects(run(input,()=>assert.fail('no output')),WebAssembly.RuntimeError);
  }
  const f=await assemble(`mov $2,%eax;lea name(%rip),%rdi;xor %esi,%esi;syscall
mov %eax,%edi;xor %esi,%esi;mov $33,%eax;syscall
xor %eax,%eax;xor %edi,%edi;lea cell(%rip),%rsi;mov $3,%edx;syscall
cmp $3,%rax;jne bad
mov $1,%eax;mov $1,%edi;syscall
mov $37,%edi;jmp done
bad:mov $99,%edi
done:mov $60,%eax;syscall
.data
name:.asciz "/data"
cell:.zero 3`,false,false);
  const image=translate(f.bytes,{files:[{path:'/data',bytes:new TextEncoder().encode('abc')}]});
  const out: number[]=[];assert.equal(await run(image,(_fd,b)=>{out.push(...b);return b.length;}),37);assert.deepEqual(out,[97,98,99]);
});


test('full signed-i32 host errors reach write, writev and sendfile without accepting a prefix',async()=>{
  for(const method of ['write','writev','sendfile']){
    const setup=method==='sendfile'?`mov $2,%eax;lea name(%rip),%rdi;xor %esi,%esi;syscall
mov %eax,%r12d;mov %eax,%esi;mov $1,%edi;xor %edx,%edx;mov $8,%r10d;mov $40,%eax`:
      method==='writev'?`mov $20,%eax;mov $1,%edi;lea vector(%rip),%rsi;mov $1,%edx`:
      `mov $1,%eax;mov $1,%edi;lea text(%rip),%rsi;mov $8,%edx`;
    const follow=method==='sendfile'?`xor %eax,%eax;mov %r12d,%edi;lea tail(%rip),%rsi;mov $3,%edx;syscall
cmp $3,%rax;jne bad;mov $11,%edx`:`mov $8,%edx`;
    const f=await assemble(`${setup};syscall
mov %rax,result(%rip)
${follow}
mov $1,%eax;mov $2,%edi;lea result(%rip),%rsi;syscall
mov $37,%edi;jmp done
bad:mov $99,%edi
done:mov $60,%eax;syscall
.data
name:.asciz "/data"
text:.ascii "abcdefgh"
vector:.quad text,8
result:.quad 0
tail:.zero 3`,false,false);
    const image=translate(f.bytes,method==='sendfile'?{files:[{path:'/data',bytes:new TextEncoder().encode('abcdefgh')}]}:{});
    for(const result of [-4096,-2147483648]){
      const output: number[]=[];let offers=0;
      assert.equal(await run(image,(fd,b)=>{
        if(fd===1){offers++;assert.deepEqual([...b],[97,98,99,100,101,102,103,104]);return result;}
        assert.equal(fd,2);output.push(...b);return b.length;
      }),37);
      assert.equal(offers,1);const data=Buffer.from(output);assert.equal(data.readBigInt64LE(),BigInt(result));
      if(method==='sendfile')assert.deepEqual([...data.subarray(8)],[97,98,99],'negative transfer did not advance the shared input position');
      else assert.equal(data.length,8);
    }
  }
});
