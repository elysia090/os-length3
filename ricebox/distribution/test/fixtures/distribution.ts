// A stand-in root and machine for tests that do not require actual Linux execution.
import {execFileSync, spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {chmodSync, linkSync, mkdirSync, rmSync, symlinkSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {zstdCompressSync} from 'node:zlib';
import {PARTS} from '../../format/machine.ts';

const os = fileURLToPath(new URL('../../../..', import.meta.url));
const sha = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');

/** A release root of a few files: a program and its links (one a hard link), set-id and sticky bits, an empty file, the package db. */
export function standIn(dir: string, version: string, add?: (root: string) => void) {
  const tree = join(dir, 'tree'), root = join(tree, 'root');
  for (const d of ['usr/bin', 'usr/lib/apk/db', 'etc/length3', 'tmp', 'root', 'var/empty']) mkdirSync(join(root, d), {recursive: true});
  writeFileSync(join(root, 'usr/bin/busybox'), Buffer.concat([Buffer.from('\x7fELF'), Buffer.alloc(4096, 7)]));
  chmodSync(join(root, 'usr/bin/busybox'), 0o755);
  symlinkSync('usr/bin', join(root, 'bin'));
  symlinkSync('busybox', join(root, 'usr/bin/sh'));
  linkSync(join(root, 'usr/bin/busybox'), join(root, 'usr/bin/busybox.same'));
  writeFileSync(join(root, 'usr/bin/su'), 'set-id\n');
  chmodSync(join(root, 'usr/bin/su'), 0o4755);
  chmodSync(join(root, 'tmp'), 0o1777);
  chmodSync(join(root, 'root'), 0o700);
  writeFileSync(join(root, 'etc/empty'), '');
  writeFileSync(join(root, 'etc/length3/shrc'), 'PS1="$ "\n'.repeat(50));
  writeFileSync(join(root, 'etc/os-release'), `NAME="ricebox"\nID=ricebox\nVERSION_ID=${version}\n`);
  writeFileSync(join(root, 'usr/lib/apk/db/installed'), 'P:busybox\nV:1\nF:usr/bin\nR:busybox\nR:sh\n\n');
  writeFileSync(join(tree, 'manifest'), `version=${version}\nbase.profile=development-standard-v1\n`);
  add?.(root);
  const tar = execFileSync('tar', ['-C', tree, '--sort=name', '--mtime=@0', '--owner=0', '--group=0', '--numeric-owner', '--format=pax',
    '--pax-option=exthdr.name=%d/PaxHeaders/%f,delete=atime,delete=ctime', '-cf', '-', 'manifest', 'root'], {maxBuffer: 1 << 28});
  const z = zstdCompressSync(tar);
  const file = join(dir, `os-length3-linux-${version}-x86_64-${sha(z)}.tar.zst`);
  writeFileSync(file, z);
  rmSync(tree, {recursive: true, force: true});
  return file;
}

/** The machine's parts as files that are only what each must look like, and the options that name them. */
export function standInMachine(work: string): string[] {
  return PARTS.flatMap(name => {
    const file = join(work, `machine-${name}`);
    writeFileSync(file, name === 'compiler' || name === 'decoder' ? Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0) : `a ${name}`);
    return [`--${name}`, file];
  });
}

/** Layers of `root` in `dir`, with a machine that cannot run (its files kept in `work`). */
export function makeWebroot(root: string, dir: string, work: string, extra: readonly string[] = []) {
  return spawnSync(process.execPath, [join(os, 'ricebox/distribution/build/distribution.ts'), root, dir, ...standInMachine(work), ...extra], {encoding: 'utf8'});
}
