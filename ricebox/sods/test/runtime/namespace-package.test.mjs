import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFileSync,mkdtempSync,mkdirSync,writeFileSync,rmSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {open,run} from '../../src/index.mjs';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

test('authenticated distribution passwd matches private native Linux and two fresh Wasm processes',()=>{
  const grants=readFileSync(process.env.SODS_INPUT_GRANTS);
  assert.equal(createHash('sha256').update(grants).digest('hex'),'49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23');
  const result=spawnSync(process.execPath,[fileURLToPath(new URL('./package-namespace.mjs',import.meta.url)),process.env.SODS_WASM],{input:grants,timeout:10000});
  assert.ifError(result.error);assert.equal(result.signal,null);assert.equal(result.status,0,result.stderr.toString());
  const receipt=JSON.parse(result.stdout);assert.equal(receipt.bytes,74);assert.equal(receipt.mode,'0100644');
  assert.equal(receipt.linux,37);assert.deepEqual(receipt.wasm,[37,37]);
  assert.equal(receipt.closedMissing,-2);assert.equal(receipt.partial,'unsupported');assert.equal(receipt.noGrant,'unsupported');
});


test('the original BusyBox reads the declared passwd file, not a host pathname',async()=>{
  const elf=readFileSync(process.env.SODS_BUSYBOX_ELF);
  assert.equal(createHash('sha256').update(elf).digest('hex'),'5b10f1705ad5250b74aa56548d72263db52c9737061db005c8186c8c295e4d63');
  const encoded=readFileSync(process.env.SODS_INPUT_GRANTS);
  assert.equal(createHash('sha256').update(encoded).digest('hex'),'49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23');
  const files=JSON.parse(encoded).map(g=>({...g,...(g.bytes?{bytes:Uint8Array.from(g.bytes)}:{})}));
  const expected=files.find(g=>g.path==='/etc/passwd').bytes.slice();
  const directory=mkdtempSync(join(tmpdir(),'sods-packaged-cat-'));
  try {
    mkdirSync(join(directory,'etc'));writeFileSync(join(directory,'etc','passwd'),expected,{mode:0o644});
    const binary=join(directory,'busybox');writeFileSync(binary,elf,{mode:0o700});
    const argv=['busybox','cat','etc/passwd'];
    const native=spawnSync(binary,argv.slice(1),{argv0:argv[0],cwd:directory,env:{},timeout:3000});
    assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,0);
    assert.equal(native.stderr.length,0);assert.deepEqual(native.stdout,Buffer.from(expected));
    const image=(await open(readFileSync(process.env.SODS_WASM)))(elf,{files});
    files.find(g=>g.bytes).bytes.fill(0);
    for(let owner=0;owner<2;owner++) {
      const out=[];assert.equal(await run(image,(fd,b)=>{assert.equal(fd,1);out.push(Buffer.from(b));return b.length;},{argv,env:[]}),0);
      assert.deepEqual(Buffer.concat(out),native.stdout);
    }
  } finally {rmSync(directory,{recursive:true,force:true});}
});
