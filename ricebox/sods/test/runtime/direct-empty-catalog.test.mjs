import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {openDirect} from '../../src/index.mjs';
import {assemble} from './support.mjs';

const cc=await readFile(process.env.SODS_WASM);
const body='mov $1,%eax;mov $1,%edi;lea text(%rip),%rsi;mov $1,%edx;syscall';
const end='mov $60,%eax;mov $37,%edi;syscall\n.section .rodata\ntext:.ascii "A"';
const args={argv:['sods'],env:[],randomBytes:new Uint8Array(16)};
// A call repeated until it earns a region. The output follows the loop.
const indirect=
    'mov $50000,%ebx;lea target(%rip),%r13;again:call *%r13;dec %ebx;jnz again\n'
    +body+';mov $60,%eax;mov $37,%edi;syscall\n'
    +'target:add %ebx,cell(%rip);xor %edx,%edx;mov $1,%dl;ret\n.data\ncell:.quad 0\n.section .rodata\ntext:.ascii "A"';
async function record(t,source,overrides={}) {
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
    if(e.observe && e.module_reserve)return {exports:{...e,
      observe(...s){const ok=e.observe(...s);if(ok===1)trace.push('indexed');return ok;},
      module_reserve(...s){trace.push('reserve');return e.module_reserve(...s);}
    }};
    if(!e.sods_prepare_direct_v1) return { exports:e };
    const exports={...e,
      sods_learning_enable(consume){trace.push('observe:'+consume);return e.sods_learning_enable(consume);},
      sods_catalog_export(){trace.push('probe');const n=e.sods_catalog_export();if(n)trace.push('export');return n;}
    };
    if(e.sods_private_recipe_retention)exports.sods_private_recipe_retention=()=>{
      trace.push('recipes');return e.sods_private_recipe_retention();
    };
    for(const name of ['catalog_resume_consuming','catalog_scope','catalog_commit','catalog_request',
      'retain_preparation','bind','bind_cursor']){
      const key='sods_'+name;
      if(e[key])exports[key]=(...s)=>{
        const result=e[key](...s);
        trace.push(name);
        if(name==='retain_preparation'||name.startsWith('bind'))assert.equal(result,1);
        return result;
      };
    }
    return {exports:{...exports,...overrides}};
  });
  const out=[];
  assert.equal(await run(fixture.bytes,(_fd,buf)=>{trace.push('write');out.push(Buffer.from(buf));return buf.length;},args),37);
  assert.deepEqual(Buffer.concat(out),fixture.native.stdout);
  return trace;
}
function checkPrivate(trace){
  assert.equal(trace[0],'recipes');
  assert.deepEqual(trace.filter(x=>x.startsWith('catalog_') || ['probe','export','indexed'].includes(x)),[]);
}
test('a private direct launch with no compiled job never opens the address catalog', async t => {
  const trace=await record(t,body+'\n'+end);
  checkPrivate(trace);
  assert.equal(trace.includes('compile'),false);
  assert.equal(trace.includes('reserve'),false);
});
test('a private direct launch retains and binds its first region without self-import', async t => {
  const trace=await record(t,indirect);
  checkPrivate(trace);
  const compile=trace.indexOf('compile'),retain=trace.indexOf('retain_preparation');
  const bind=trace.findIndex(x=>x==='bind'||x==='bind_cursor');
  assert.ok(trace.indexOf('reserve')>=0 && trace.indexOf('reserve')<compile,trace.join(','));
  assert.ok(compile>=0 && compile<retain && retain<bind && bind<trace.indexOf('write'),trace.join(','));
});
test('an older private owner still exports observations without self-import', async t => {
  const trace=await record(t,body+'\n'+end,{sods_private_recipe_retention:undefined});
  assert.equal(trace[0],'observe:0');
  assert.ok(trace.includes('export') && trace.includes('indexed'),trace.join(','));
  assert.deepEqual(trace.filter(x=>x.startsWith('catalog_')),[]);
});
test('a root without owner-local retention keeps the scoped reader', async t => {
  const trace=await record(t,body+'\n'+end,{sods_retain_preparation:undefined});
  assert.equal(trace[0],'observe:1');
  assert.ok(trace.includes('catalog_scope') && trace.includes('catalog_commit'),trace.join(','));
});
test('a root without owner-local retention can still bind after a catalog request', async t => {
  const trace=await record(t,indirect,{sods_retain_preparation:undefined});
  assert.equal(trace[0],'observe:1');
  assert.ok(trace.includes('catalog_scope') && trace.includes('catalog_commit'),trace.join(','));
  assert.ok(trace.includes('compile') && trace.some(s=>s==='bind'||s==='bind_cursor'),trace.join(','));
});

test('repeated Direct launches instantiate the same compiled code with fresh memory and table', async t => {
  const fixtures=await Promise.all(['A','B'].map(letter=>assemble(indirect.replace('"A"','"'+letter+'"'))));
  const run=await openDirect(cc), regions=[];
  const Original=WebAssembly.Instance;
  t.mock.method(WebAssembly,'Instance',function(module,imports){
    const instance=new Original(module,imports);
    if(imports?.engine?.target)regions.push({module,...imports.engine});
    return instance;
  });
  for(const f of fixtures) {
    const out=[];
    assert.equal(await run(f.bytes,(_fd,b)=>{out.push(Buffer.from(b));return b.length;},args),37);
    assert.deepEqual(Buffer.concat(out),f.native.stdout);
  }
  assert.equal(regions.length,2);
  const [a,b]=regions;
  assert.equal(a.module,b.module);
  assert.notEqual(a.memory,b.memory);
  assert.notEqual(a.table,b.table);
});

test('a Direct size hint follows the input object but never selects its bytes', async t => {
  const source = letter => 'jmp start\nfn:inc %r12;ret\nstart:.rept 360\ncall fn\n.endr\n' + body + ';' + end.replace('"A"', '"'+letter+'"');
  const [a,b] = await Promise.all([assemble(source('A')), assemble(source('B'))]);
  const run = await openDirect(cc), other = await openDirect(cc);
  const Original = WebAssembly.Instance;
  const hints = [];
  t.mock.method(WebAssembly, 'Instance', function(...args) {
    const instance = new Original(...args), e = instance.exports;
    if (!e.sods_prepare_direct_v1) return instance;
    return {exports: {...e, sods_hint_starts(count) {
      hints.push(count);
      e.sods_hint_starts(count);
    }}};
  });
  const input = new Uint8Array(a.bytes);
  async function check(runner, bytes, expected) {
    const out = [];
    assert.equal(await runner(bytes, (_fd,chunk) => {
      out.push(Buffer.from(chunk));
      return chunk.length;
    }, args), 37);
    assert.deepEqual(Buffer.concat(out), expected.native.stdout);
  }
  await check(run, input, a);
  await check(run, new Uint8Array(input), a);
  await check(other, input, a);
  assert.deepEqual(hints, []);
  input.set(b.bytes);
  await check(run, input, b);
  assert.equal(hints.length, 1);
  assert.ok(hints[0] >= 360);
});
