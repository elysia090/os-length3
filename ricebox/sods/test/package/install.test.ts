import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import {createHash, randomBytes} from 'node:crypto';
import {mkdir, mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {createRequire} from 'node:module';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {test} from 'node:test';
import {requireMappedCompiler} from '../../src/sdk/compiler-abi.ts';
import {installArchive, packageManifest, sourceRoot, stageConsumer} from './support.ts';

const hash = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');

async function verifyCompilerBoundary(previous: string): Promise<void> {
  const bytes = await readFile(previous);
  assert.equal(hash(bytes), 'bd94f6757442e1a1dc8850f47879508910e55cbbeb0151ada1335d8f87288e99');
  const compiled = new WebAssembly.Module(bytes);
  assert(WebAssembly.Module.exports(compiled).some(entry => entry.name === 'mappedBlock' && entry.kind === 'function'));
  assert.throws(() => requireMappedCompiler(compiled),
    /Incompatible Sods mapped compiler: missing function export "mappedProof"/);
}

test('offline installed Sods runs the same Linux ELF through all owners in Node and a real Worker', async () => {
  const build = process.env.SODS_PACKAGE_DIR;
  assert(build, 'build the package and set SODS_PACKAGE_DIR');
  const metadata = await packageManifest();
  for (const declaration of ['userspace.d.mts', 'src/mapped.d.mts', 'src/write-ticket.d.mts'])
    assert(metadata.files.includes(declaration), 'missing public declaration: ' + declaration);
  const archive = resolve(build, metadata.name + '-' + metadata.version + '.tgz');
  const work = await mkdtemp(join(tmpdir(), 'sods-install-'));
  try {
    if (process.env.SODS_PREVIOUS_COMPILER) await verifyCompilerBoundary(process.env.SODS_PREVIOUS_COMPILER);
    const consumer = join(work, 'consumer');
    await mkdir(consumer);
    await installArchive(archive, consumer, join(work, 'empty-cache'));
    const installed = createRequire(join(consumer, 'package.json'));
    const root = join(consumer, 'node_modules', metadata.name);
    assert.equal(hash(await readFile(installed.resolve('sods/compiler.wasm'))),
      hash(await readFile(resolve(build, 'sods.wasm'))));
    for (const entry of metadata.files) {
      if (entry === 'compiler.wasm') continue;
      assert.equal(hash(await readFile(resolve(root, entry))), hash(await readFile(new URL(entry, sourceRoot))), entry);
    }
    for (const entry of ['userspace.mjs', 'userspace.d.mts'])
      await assert.rejects(readFile(join(root, 'src', entry)), {code: 'ENOENT'});

    const nonce = randomBytes(8).toString('hex');
    const file = join(work, 'guest');
    await writeFile(file + '.s', `.global _start
.text
_start:
# Enough returns to earn one translation, which the image's owner counts.
mov $5000,%ebx
lap: lea warm(%rip),%r11
call *%r11
dec %ebx
jnz lap
mov handler_cell(%rip),%r11
call *%r11
mov $60,%eax
mov $37,%edi
syscall
warm: inc %r12
ret
handler:
mov $1,%eax
mov $1,%edi
lea message(%rip),%rsi
mov $16,%edx
syscall
mov $1,%eax
mov $2,%edi
lea error(%rip),%rsi
mov $3,%edx
syscall
ret
.section .rodata
message:.ascii "${nonce}"
error:.byte 0,255,10
.balign 8
handler_cell:.quad handler
`);
    execFileSync('as', ['--64', file + '.s', '-o', file + '.o']);
    execFileSync('ld', ['--build-id=none', '-o', file, file + '.o']);
    const native = spawnSync(file, [], {cwd: consumer, timeout: 2_000});
    assert.ifError(native.error);
    assert.equal(native.signal, null);
    assert.equal(native.status, 37);
    assert.deepEqual(native.stdout, Buffer.from(nonce));
    assert.deepEqual(native.stderr, Buffer.from([0, 255, 10]));
    const expected = {status: 37, stdout: native.stdout.toString('hex'), stderr: native.stderr.toString('hex')};
    const child = await stageConsumer('consumer', consumer);
    const report = JSON.parse(execFileSync(process.execPath, ['--no-experimental-strip-types', child, file],
      {cwd: consumer, encoding: 'utf8', timeout: 8_000}));
    const wanted = {
      imageBytes: expected, imageModule: expected, fixed: expected, direct: expected,
      externalBytes: expected, externalModule: expected, mappedBytes: expected, mappedModule: expected, imageUnits: 1,
    };
    assert.deepEqual(report, [wanted, wanted]);
  } finally {
    await rm(work, {recursive: true, force: true});
  }
});
