// A Linux capsule for the system Prompt (../format/system-release.ts): this tree's kernel and compiler, the Prompt's
// owner as the first program, and one static program as the shell at its terminal.
//
//   node ricebox/distribution/verification/stage-system-prompt.ts SHELL OUT [--workspace] [--durability]
//
// SHELL is a static x86-64 program that is a shell when it is called sh (Debian's busybox-static). --workspace makes
// a disk required, as /work; --durability adds the command that shows what reached it. Writes OUT, a new directory,
// and prints the digest that pins it.
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {parseArgs} from 'node:util';
import {buildMachine} from '../build/machine.ts';
import {parseSystemRelease, systemObjects} from '../format/system-release.ts';
import {initialRoot} from '../runtime/guest-machine.ts';

const {values: {workspace, durability}, positionals: [shell, out]} = parseArgs({allowPositionals: true,
  options: {workspace: {type: 'boolean'}, durability: {type: 'boolean'}}});
if (!shell || !out || durability && !workspace) throw new Error('usage: stage-system-prompt.ts SHELL OUT [--workspace [--durability]]');

const work = mkdtempSync(join(tmpdir(), 'system-prompt-'));
/** A static program of this tree. */
function program(source: string): Uint8Array {
  const file = join(work, 'program');
  const {status, stderr} = spawnSync(process.env.CC ?? 'cc', ['-static', '-O2', '-Wl,--build-id=none', '-Wall', '-Wextra', '-Werror',
    fileURLToPath(new URL(source, import.meta.url)), '-o', file], {encoding: 'utf8'});
  if (status !== 0) throw new Error(stderr || 'no C compiler');
  return readFileSync(file);
}
try {
  const DIRECTORY = 0o040755, PROGRAM = 0o100755;
  const initramfs = initialRoot(program('../../prompt/guest/init.c'), [
    ...['proc', 'tmp', 'work', 'usr', 'usr/bin'].map((name): [string, number] => [name, name === 'tmp' ? 0o041777 : DIRECTORY]),
    ['usr/bin/sh', PROGRAM, readFileSync(shell)],
    ...durability ? [['usr/bin/ricebox-workspace-durability', PROGRAM, program('workspace-durability.c')] as [string, number, Uint8Array]] : [],
  ]);
  const {kernel, compiler} = buildMachine(), objects = {kernel, initramfs, compiler};
  const digest = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');
  mkdirSync(out);
  for (const name of systemObjects) writeFileSync(join(out, `${name}.object`), objects[name]);
  const release = Buffer.from(`${JSON.stringify({
    format: 'linux-release-v2', ramBytes: 512 << 20,
    command: `rdinit=/init console=ttyS0,115200 panic=-1 -- ${workspace ? '--prompt-workspace ' : ''}--prompt-argv /usr/bin/sh -i`,
    objects: Object.fromEntries(systemObjects.map(name => [name, {file: `${name}.object`, bytes: objects[name].length, sha256: digest(objects[name])}])),
  })}\n`);
  parseSystemRelease(release);
  writeFileSync(join(out, 'release.json'), release);
  console.log(digest(release));
} finally { rmSync(work, {recursive: true, force: true}); }
