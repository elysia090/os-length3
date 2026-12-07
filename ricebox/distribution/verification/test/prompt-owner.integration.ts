// Scoped Linux proof: two real open PTYs, the production owner and actual prompt attach. The fixture
// supplies a guest, not the OCI handoff; this is deliberately not a proof of an interactive muk start.
import assert from 'node:assert/strict';
import {before, test} from 'node:test';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

const terminal=fileURLToPath(new URL('../../terminal/',import.meta.url));
const adapter=fileURLToPath(new URL('fixtures/owner-pty.py',import.meta.url));
const target=resolve(process.env.CARGO_TARGET_DIR || join(terminal,'target'));
before(()=>{
  if(process.platform==='linux') execFileSync('cargo',['build','--locked','--manifest-path',join(terminal,'Cargo.toml'),
    '--target-dir',target,'--bin','prompt','--example','owner-pty'],{stdio:'inherit'});
});
for(const [mode,code,bytes] of [['drain',37,512*1024],['pending',143,0],['held',129,4096],
  ['stalled-term',143,null],['holder-int',130,0],['startup-stop',143,0],['startup-exit',37,0]] as const){
  test('Linux PTY owner: '+mode,{skip:process.platform!=='linux'},()=>{
    const dir=mkdtempSync(join(tmpdir(),'ricebox-pty-'));
    try{
      const r=JSON.parse(execFileSync('python3',[adapter,join(target,'debug/examples/owner-pty'),join(target,'debug/prompt'),mode],
        {cwd:dir,encoding:'utf8',timeout:25_000}));
      assert.deepEqual({code:r.code,pending:r.pending},{code,pending:mode==='pending'});
      if (bytes===null) {
        assert.ok(r.stalledBytes>0 && r.stalledBytes<=r.capacity);
        assert.equal(r.bytes,r.stalledBytes);
        assert.equal(r.resized,true);
      } else assert.equal(r.bytes,bytes);
      assert.equal(r.exact,true);assert.equal(r.tty,true);assert.equal(r.flags,true);assert.equal(r.mask,'restored');
      assert.equal(r.stderr,'');assert.equal(r.pids.length,mode.startsWith('startup-')?1:2);assert.equal(r.gone,true);
    }finally{rmSync(dir,{recursive:true,force:true});}
  });
}
