import test from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import {chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {translate} from './native-oracle.mjs';
import {run} from '../src/index.mjs';

const root = mkdtempSync(join(tmpdir(), 'sods-processes-'));
chmodSync(root, 0o755);
test.after(() => rmSync(root, {recursive: true, force: true}));
const text = value => new TextEncoder().encode(value);

test('fork, pipes, signals, wait and exec do what Linux does', async () => {
  const program = join(root, 'program');
  const source = new URL('processes.c', import.meta.url).pathname;
  const compile = (name, ...options) => execFileSync('gcc', ['-O1', '-w', ...options, '-o', join(root, name), source]);
  compile('program', '-static');
  // One program goes to any address. The other one has the first one's.
  compile('moves', '-static-pie', '-DOTHER=5');
  compile('stays', '-static', '-DOTHER=70');
  mkdirSync(join(root, 'etc'));
  const files = {plain: ['echo\n', 0o755], text: ['plain text', 0o644], script: ['#!/program  a b \n', 0o755]};
  for (const [name, [content, mode]] of Object.entries(files)) {
    writeFileSync(join(root, 'etc', name), content);
    chmodSync(join(root, 'etc', name), mode);
  }
  // Linux runs it as an ordinary process under the same names.
  const script = `import os,sys
os.unshare(os.CLONE_NEWNS); os.mkdir(sys.argv[1]+'/dev')
import subprocess
for device in ('/dev/null','/dev/zero'):
    open(sys.argv[1]+device,'w').close(); subprocess.run(['mount','--bind',device,sys.argv[1]+device],check=True)
os.chroot(sys.argv[1]); os.chdir('/'); os.setgid(65534); os.setuid(65534); os.execve('/program',['program','/program'],{})`;
  const native = spawnSync('python3', ['-c', script, root], {timeout: 20000});
  assert.ifError(native.error);
  assert.equal(native.signal, 'SIGTERM', native.stderr.toString());

  const image = translate(readFileSync(program), {files: [
    {path: '/', complete: true}, {path: '/program', program: true}, {path: '/etc', complete: true},
    ...['moves', 'stays'].map(name => ({path: '/' + name, bytes: new Uint8Array(readFileSync(join(root, name))), mode: 0o755})),
    ...Object.entries(files).map(([name, [content, mode]]) => ({path: '/etc/' + name, bytes: text(content), mode})),
  ]});
  let output = '';
  const write = (fd, bytes) => { output += Buffer.from(bytes); return bytes.length; };
  const status = await run(image, write, {argv: ['program', '/program'], env: [], randomBytes: new Uint8Array(16), realtimeMilliseconds: Date.now});
  assert.deepEqual(output.split('\n'), native.stdout.toString().split('\n'));
  assert.equal(status, 128 + 15);
});
