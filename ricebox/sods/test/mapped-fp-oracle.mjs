import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';import {join} from 'node:path';import {fileURLToPath} from 'node:url';import {spawnSync} from 'node:child_process';import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';
if(process.platform!=='linux'||process.arch!=='x64'||!process.env.SODS_WASM) throw Error('This differential requires native AMD64 Linux and SODS_WASM');
const sha=b=>createHash('sha256').update(b).digest('hex'), compiler=readFileSync(process.env.SODS_WASM);
const temp=mkdtempSync(join(tmpdir(),'sods-scalar-fp-')), binary=join(temp,'oracle');
try {
const build=spawnSync(process.env.CC??'cc',['-O2',fileURLToPath(new URL('./scalar-fp-native.c',import.meta.url)),'-o',binary],{encoding:'utf8'});assert.ifError(build.error);assert.equal(build.status,0,build.stderr);
const t0=performance.now(),src=spawnSync(binary,[],{maxBuffer:64<<20});
assert.equal(src.status,0);assert.equal(src.stderr.length,0);const b=src.stdout;assert.equal(b.length,1238496*28);
const {instance:{exports:cc}}=await WebAssembly.instantiate(compiler), t1=performance.now();
for(let off=0;off<b.length;off+=28){
 const control=b.readUInt16LE(off),flags=b[off+2],op=b[off+3],a=b.readBigUInt64LE(off+4),s=b.readBigUInt64LE(off+12),want=b.readBigUInt64LE(off+20);
 const got=BigInt.asUintN(64,cc.mappedFp64(op,a,s,control));
 if(got!==want||cc.mappedFpFlags()!==flags)throw Error([off,op,a.toString(16),s.toString(16),flags,want.toString(16)].join('/'));
}
console.log(JSON.stringify({nativeOracle:'AMD64 host intrinsic instructions, bits and all six exception flags; fixed corners plus seeded uniforms',records:b.length/28,controls:16,ops:14,receiptBytes:b.length,receiptSha256:sha(b),compilerSha256:sha(compiler),nativeOracleMs:t1-t0,wasmMs:performance.now()-t1}));

} finally {rmSync(temp,{recursive:true,force:true});}
