import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {test} from 'node:test';
import {bundle} from '../../deployment/bundle.ts';
import {expectedFailure} from '../programs.ts';
import {table} from '../commands.ts';

test('comparison helpers import without launching a CLI and preserve OCI bundle inputs',()=>{
  const config=JSON.parse(bundle('/fixture/root',['/usr/bin/sh','-c','printf ok'],['LANG=C'],{uid:123,gid:456}));
  assert.deepEqual(config.process.args,['/usr/bin/sh','-c','printf ok']);
  assert.deepEqual(config.root,{path:'/fixture/root',readonly:true});
  assert.deepEqual(config.linux.uidMappings,[{containerID:0,hostID:123,size:1}]);
  assert.deepEqual(config.linux.gidMappings,[{containerID:0,hostID:456,size:1}]);
});

test('required work cannot pass by agreeing on a failed native reference',()=>{
  const expected='subject=CN=localhost\n';
  const ok={status:0,stdout:expected,stderr:''};
  const missing={status:1,stdout:'',stderr:'\nCannot open /etc/ssl/openssl.cnf'};
  assert.equal(expectedFailure(expected,ok,ok),'');
  assert.equal(expectedFailure(expected,missing,missing),
    'native exit 1, missing expected output: Cannot open /etc/ssl/openssl.cnf; machine exit 1, missing expected output: Cannot open /etc/ssl/openssl.cnf');
  assert.equal(expectedFailure(expected,ok,missing),
    'machine exit 1, missing expected output: Cannot open /etc/ssl/openssl.cnf');
  assert.equal(expectedFailure(expected,missing,ok),
    'native exit 1, missing expected output: Cannot open /etc/ssl/openssl.cnf');
  const timeout={status:'no end',stdout:expected,stderr:''};
  assert.equal(expectedFailure(expected,timeout,timeout),'native no end; machine no end');
  assert.equal(expectedFailure(expected,ok,{status:0,stdout:'',stderr:''}),'machine exit 0, missing expected output');
  assert.equal(expectedFailure(expected,ok,{status:null,stdout:'',stderr:'',error:'box could not start'}),
    'machine no observed exit, missing expected output: box could not start');
});

test('the recorded command table names its current verifier without regenerating evidence',()=>{
  const recorded=readFileSync(new URL('../../etc/length3/commands',import.meta.url),'utf8');
  const generated=table(new Map(),[]);
  assert.equal(generated.split('\n')[0],recorded.split('\n')[0]);
  assert.match(generated,/ricebox\/distribution\/verification\/commands\.ts/);
});
