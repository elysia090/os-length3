// The Linux machine a page runs a root in, made from this tree and put beside a root's layers: the compiler
// (ricebox/sods), the decoder of the packs, an unmodified kernel, its first program and the maker of boxes
// (ricebox/muk). Each is a blob named by its digest, and machine.json says which. Whatever is newer than its
// sources is not made again.
//
//   node ricebox/distribution/build/machine.ts WEB
//   node ricebox/distribution/build/machine.ts --parts DIRECTORY
//
// The second writes the parts as files named compiler, decoder, kernel, init and muk. RICEBOX_MACHINE names such a
// directory: a part it holds is used as it is, and only the others are made.
// By build/distribution.ts for a root made here, and by a product's build for a root released without a machine
// (why/app/vite.config.ts).
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync} from 'node:fs';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {gzipSync} from 'node:zlib';
import {PARTS, readMachine, WARM, type MachineAssets, type MachineBytes} from '../format/machine.ts';
import type {About, Blob} from '../format/manifest.ts';

const OS = fileURLToPath(new URL('../../..', import.meta.url));
const at = (path: string) => join(OS, path);
/** Where what is built is kept (CARGO_TARGET_DIR is honoured, as cargo honours it). */
const target = () => process.env.CARGO_TARGET_DIR ? resolve(OS, process.env.CARGO_TARGET_DIR) : at('target');

function newest(path: string): number {
  if (!existsSync(path)) return 0;
  const stat = statSync(path);
  if (!stat.isDirectory()) return stat.mtimeMs;
  return Math.max(stat.mtimeMs, ...readdirSync(path).map(name => newest(join(path, name))));
}
function make(out: string, sources: string[], what: string, command: string, args: string[], cwd = OS): string {
  if (existsSync(out) && statSync(out).mtimeMs > Math.max(...sources.map(path => newest(at(path))))) return out;
  mkdirSync(dirname(out), {recursive: true});
  const run = spawnSync(command, args, {cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 64 << 20});
  if (run.error || run.status !== 0 || !existsSync(out)) {
    throw new Error(`ricebox: ${what} was not built\n${run.error?.message ?? run.stderr.split('\n').slice(-40).join('\n')}`);
  }
  return out;
}

/** One program of C without a library, for x86-64 Linux (ricebox/toolchain/build.sh). */
function program(source: string, name: string) {
  const out = join(target(), 'muk', name);
  return make(out, ['ricebox/muk/src', 'ricebox/toolchain'], `${name} (made on Linux, for x86-64, by a C compiler)`,
    'sh', [at('ricebox/toolchain/build.sh'), at(source), out]);
}
export const buildMuk = () => program('ricebox/muk/src/muk.c', 'muk');
const buildInit = () => program('ricebox/muk/src/init/session.c', 'session-init');

function buildDecoder() {
  const out = join(target(), 'wasm32-unknown-unknown/release/ricebox_decoder.wasm');
  // From the compiler's directory: its pinned Rust has the target.
  return make(out, ['ricebox/distribution/decoder'], 'the decoder', 'cargo', ['build', '--locked', '--release', '--lib',
    '--target', 'wasm32-unknown-unknown', '--target-dir', target(), '--manifest-path', at('ricebox/distribution/decoder/Cargo.toml')], at('ricebox/sods'));
}
function buildCompiler() {
  const build = join(target(), 'sods');
  return make(join(build, 'sods.wasm'), ['ricebox/sods/src', 'ricebox/sods/Cargo.toml', 'ricebox/sods/Makefile'], 'the compiler',
    'make', ['-C', at('ricebox/sods'), `BUILD=${build}`, 'compiler']);
}
function buildKernel() {
  // Its configuration names it, so a tree with another one makes another kernel.
  const recipe = createHash('sha256');
  for (const name of ['session.sh', 'build-session.sh']) recipe.update(readFileSync(at(`ricebox/sods/linux/${name}`)));
  const out = join(target(), 'kernel', `vmlinux-${recipe.digest('hex').slice(0, 16)}`);
  return make(out, [], 'the kernel (it needs a C compiler, make, flex, bison, bc, xz and libelf\'s headers)', 'sh', [at('ricebox/sods/linux/build-session.sh'), out]);
}

/** The machine, each part made from this tree unless its file is given, here or in RICEBOX_MACHINE. */
export function buildMachine(given: Partial<Record<(typeof PARTS)[number], string>> = {}): MachineBytes {
  const made = {compiler: buildCompiler, decoder: buildDecoder, kernel: buildKernel, init: buildInit, muk: buildMuk};
  const kept = process.env.RICEBOX_MACHINE && resolve(OS, process.env.RICEBOX_MACHINE);
  if (kept && !existsSync(kept)) throw new Error(`ricebox: RICEBOX_MACHINE is not a directory: ${kept}`);
  const held = (name: string) => kept && existsSync(join(kept, name)) ? join(kept, name) : undefined;
  return Object.fromEntries(PARTS.map(name => [name, readFileSync(given[name] ?? held(name) ?? made[name]())])) as unknown as MachineBytes;
}

/** Bytes as a blob of the web root `web`: compressed without a name or time, so the same bytes give the same blob. */
export function putBlob(web: string, bytes: Uint8Array): Blob {
  const stored = gzipSync(bytes, {level: 9}), sha256 = createHash('sha256').update(stored).digest('hex');
  const path = `blobs/${sha256}.bin`;
  mkdirSync(join(web, 'blobs'), {recursive: true});
  if (!existsSync(join(web, path))) writeFileSync(join(web, path), stored);
  return {path, sha256, size: stored.length, bytes: bytes.length};
}

/** Put the machine beside the web root at `web`. What machine.json says. */
export function putMachine(web: string, machine: MachineBytes = buildMachine()): MachineAssets {
  const said = readMachine(Object.fromEntries(PARTS.map(name => [name, putBlob(web, machine[name])])));
  const file = join(web, 'machine.json'), json = `${JSON.stringify(said)}\n`;
  if (!existsSync(file) || readFileSync(file, 'utf8') !== json) {
    writeFileSync(`${file}.new`, json);
    renameSync(`${file}.new`, file);
    // What was saved of another machine cannot go on in this one.
    rmSync(join(web, WARM), {force: true});
  }
  return said;
}

/** Put a machine beside the web root at `web`, unless its index carries one. */
export function completeRoot(web: string) {
  const json = (name: string) => JSON.parse(readFileSync(join(web, name), 'utf8'));
  if (!json((json('webroot.json') as About).index.path).machine) putMachine(web);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [first, directory] = process.argv.slice(2), web = first === '--parts' ? directory : first;
  if (!web) throw new Error('Usage: machine.ts WEB_ROOT, or machine.ts --parts DIRECTORY');
  if (first === '--parts') {
    const machine = buildMachine();
    mkdirSync(web, {recursive: true});
    for (const name of PARTS) writeFileSync(join(web, name), machine[name]);
  } else for (const [name, {path, size}] of Object.entries(putMachine(resolve(web)))) console.log(`${name}: ${path} (${size} bytes)`);
}
