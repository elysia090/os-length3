#!/usr/bin/env node
// node ricebox/distribution/deployment/run.ts [--root DIR] [--cwd DIR] [--env NAME=VALUE]... PROGRAM [args...]
//
// Run an x86-64 Linux program in the machine of this source tree (../build/machine.ts). PROGRAM is a file of this
// computer that needs no other, or with --root a path inside that unpacked root. Its input, output and errors are
// this process's, and so is its exit status.
import {readFileSync} from 'node:fs';
import {basename} from 'node:path';
import {FileTree} from '../../sods/src/sdk/tree.ts';
import {buildMachine} from '../build/machine.ts';
import {directoryTree, startGuest} from './guest.ts';

const args = process.argv.slice(2), env: string[] = [];
let directory: string | undefined, cwd = '/';
while (args[0]?.startsWith('--')) {
  const flag = args.shift()!, value = args.shift();
  if (value === undefined || value.startsWith('--')) throw new Error(`${flag} requires a value`);
  if (flag === '--root') directory = value;
  else if (flag === '--cwd') cwd = value;
  else if (flag === '--env') env.push(value);
  else throw new Error(`Unknown option: ${flag}`);
}
let [program, ...rest] = args;
if (!program) throw new Error('Expected a program to run');
let root: FileTree;
if (directory) root = directoryTree(directory);
else {
  const path = `/bin/${basename(program)}`;
  (root = new FileTree()).put(path, readFileSync(program), 0o755);
  program = path;
}

const write = (stream: NodeJS.WriteStream) => (bytes: Uint8Array) =>
  stream.write(bytes) ? undefined : new Promise<void>(done => stream.once('drain', done));
const guest = await startGuest(buildMachine(), root, {output: write(process.stdout), errors: write(process.stderr)});
const ended = guest.run({argv: [program, ...rest], cwd, terminal: false,
  env: ['PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin', 'HOME=/root', ...env]});
await guest.ready();
process.stdin.on('data', (bytes: Buffer) => guest.input(bytes)).on('end', () => guest.end());
const status = await ended;
process.stdin.destroy();
await guest.close();
// As a shell says it: a signal's number after 128.
process.exitCode = status & 0x7f ? 128 + (status & 0x7f) : status >> 8;
