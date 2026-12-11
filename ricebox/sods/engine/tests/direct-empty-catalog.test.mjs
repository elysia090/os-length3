import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {openDirect} from '../../src/index.mjs';
import {assemble} from './support.mjs';

const cc=await readFile(process.env.SODS_WASM);
const body='mov $1,%eax;mov $1,%edi;lea text(%rip),%rsi;mov $1,%edx;syscall';
const end='mov $60,%eax;mov $37,%edi;syscall\n.section .rodata\ntext:.ascii "A"';
const args={argv:['sods'],env:[],randomBytes:new Uint8Array(16)};
async function record(t,source) {
  const fixture=await assemble(source);
  assert.equal(fixture.native.status,37);
  const run=await openDirect(cc), trace=[];
  const Original=WebAssembly.Instance, compile=WebAssembly.compile;
  t.mock.method(WebAssembly,'compile',function(bytes) {
    trace.push('compile');
    return compile.call(this,bytes);
  });
  t.mock.method(WebAssembly,'Instance',function(...args) {
    const e=new Original(...args).exports;
    if(!e.sods_prepare_direct) return { exports:e };
    return {exports:{...e,
      sods_learning_enable(consume){trace.push('observe:'+consume);return e.sods_learning_enable(consume);},
      sods_catalog_resume_consuming(...s){trace.push('consume');return e.sods_catalog_resume_consuming(...s);},
      sods_catalog_request(field){if(field===0)trace.push('request');return e.sods_catalog_request(field);}
    }};
  });
  const out=[];
  assert.equal(await run(fixture.bytes,(_fd,buf)=>{trace.push('write');out.push(Buffer.from(buf));return buf.length;},args),37);
  assert.deepEqual(Buffer.concat(out),fixture.native.stdout);
  assert.equal(trace[0],'observe:0');
  assert.equal(trace.filter(x=>x==='consume').length,1);
  assert.ok(trace.indexOf('request')<0||trace.indexOf('consume')<trace.indexOf('request'));
  return trace;
}
test('pristine direct catalog only observes until the first output checkpoint', async t => {
  const trace=await record(t,body+'\n'+end);
  assert.ok(trace.indexOf('write')<trace.indexOf('consume'));
  assert.equal(trace.includes('compile'),false);
});
test('a real first indirect preparation can publish after the fresh transition', async t => {
  const trace=await record(t,
    'lea target(%rip),%r13;call *%r13;mov $60,%eax;mov $37,%edi;syscall\n'
    +'target:\n'+body+'\nret\n.section .rodata\ntext:.ascii "A"');
  assert.ok(trace.includes('compile'),trace.join(','));
  assert.ok(trace.indexOf('consume')<trace.indexOf('compile'));
  assert.ok(trace.indexOf('compile')<trace.indexOf('write'));
});
