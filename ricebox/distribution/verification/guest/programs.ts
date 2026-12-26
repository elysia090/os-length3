// Programs that use one part of Linux or of the processor each (programs/), built here, run natively and in the
// machine: both must say the same and end the same.
//
//   node ricebox/distribution/verification/guest/programs.ts [NAME]...
//
// Then lines of a shell, by the same static BusyBox on both (BUSYBOX, else the one on PATH): jobs, traps, pipes.
// CC (musl-gcc, else cc) makes the C ones; the Rust and Go ones run where rustc has the musl target and Go is there.
import {spawnSync, type SpawnSyncReturns} from 'node:child_process';
import {mkdirSync, readFileSync, readdirSync, rmSync, symlinkSync} from 'node:fs';
import {constants} from 'node:os';
import {join, parse} from 'node:path';
import {fileURLToPath} from 'node:url';
import {FileTree} from '../../../sods/src/sdk/tree.ts';
import {buildMachine} from '../../build/machine.ts';
import {startGuest} from '../../deployment/guest.ts';

const signals = Object.fromEntries(Object.entries(constants.signals).map(([name, number]) => [number, name]));
const HERE = fileURLToPath(new URL('programs', import.meta.url)), OUT = fileURLToPath(new URL('../../../../target/guest-programs', import.meta.url));
const RICEBOX = fileURLToPath(new URL('../../..', import.meta.url));
const ARGS = ['a', 'b'];
const succeeds = (command: string, args: string[], cwd?: string, env?: NodeJS.ProcessEnv) => {
  const run = spawnSync(command, args, {cwd, env: {...process.env, ...env}, encoding: 'utf8'});
  if (run.error || run.status !== 0) throw new Error(run.error?.message ?? run.stderr);
};
const has = (command: string, ...args: string[]) => spawnSync(command, args, {encoding: 'utf8'}).stdout ?? '';
const cc = process.env.CC ?? (has('sh', '-c', 'command -v musl-gcc') ? 'musl-gcc' : 'cc');
const MUSL = 'x86_64-unknown-linux-musl';

interface Program { name: string; source: string; build(out: string): void }
const makers: Record<string, ((source: string) => Program['build']) | null> = {
  // A test marked "sods: stripped" is built as a distribution ships a program.
  '.c': source => out => succeeds(cc, ['-static', '-O2', '-pthread', '-w',
    ...(readFileSync(source, 'utf8').includes('sods: stripped') ? ['-s'] : []), source, '-o', out, '-lm']),
  '.rs': has('rustup', 'target', 'list', '--installed').includes(MUSL)
    ? source => out => succeeds('rustc', ['-O', '--edition', '2021', '--target', MUSL, '-C', 'target-feature=+crt-static', source, '-o', out]) : null,
  '.go': has('go', 'version') ? source => out => succeeds('go', ['build', '-o', out, source], undefined, {CGO_ENABLED: '0'}) : null,
};
const only = process.argv.slice(2);
/** What a shell's jobs, traps and pipes come to, by name. */
const LINES: Record<string, string> = {
  'background and wait': 'sleep 1 & echo READY; wait; echo DONE',
  'producer and consumer together': 'i=0; while [ $i -lt 200 ]; do echo line $i; i=$((i+1)); done | (while read l; do echo "$l"; done) | wc -l',
  '65 MiB through a pipe': 'dd if=/dev/zero bs=1M count=65 2>/dev/null | wc -c',
  '65 MiB checksum': 'dd if=/dev/zero bs=1M count=65 2>/dev/null | sha256sum',
  'trap USR1': 'trap "echo got USR1" USR1; kill -USR1 $$; echo after',
  'trap TERM and INT, cleanup': 'trap "echo cleanup TERM" TERM; trap "echo cleanup INT" INT; kill -TERM $$; kill -INT $$; echo after',
  'trap from a child while waiting': 'trap "echo cleanup" USR1; (sleep 1; kill -USR1 $$) & wait; echo "after $?"',
  'untrapped TERM': 'kill -TERM $$; echo not here',
  'ignored TERM': 'trap "" TERM; kill -TERM $$; echo still here',
  'SIGPIPE': '(yes; echo "yes ended $?" >&2) | head -n 1',
  'kill a background job': 'sleep 30 & p=$!; kill $p; wait $p; echo "status $?"',
  'jobs run at once': 'sleep 1 & sleep 1 & sleep 1 & wait; echo three',
  'exit status through a pipe': 'false | true; echo $?; (exit 3) | (exit 4); echo $?',
  'wait for one of two': 'sleep 2 & a=$!; (sleep 1; exit 7) & b=$!; wait $b; echo "b $?"; wait $a; echo "a $?"',
  'timeout kills': 'timeout 1 sleep 5; echo "status $?"',
};
const APPLETS = ['sh', 'sleep', 'wc', 'dd', 'sha256sum', 'yes', 'head', 'timeout', 'false', 'true'];

const programs: Program[] = [];
for (const file of readdirSync(HERE).sort()) {
  const {name, ext} = parse(file), source = join(HERE, file);
  if (!(ext in makers)) continue;
  const make = makers[ext];
  if (make) programs.push({name, source, build: make(source)}); else console.log(`skip ${name} (nothing here makes ${ext})`);
}
// The filter muk puts over every box, set and tried by muk's own check of it.
const filter = join(RICEBOX, 'muk/test/box/filter.c');
programs.push({name: 'muk-filter', source: filter, build: out => succeeds('sh', [join(RICEBOX, 'toolchain/build.sh'), filter, out])});

rmSync(OUT, {recursive: true, force: true});
mkdirSync(OUT, {recursive: true});
const chosen = programs.filter(({name}) => !only.length || only.includes(name));
const busybox = process.env.BUSYBOX ?? has('sh', '-c', 'command -v busybox').trim();
const lines = busybox ? Object.entries(LINES).filter(([name]) => !only.length || only.includes(name)) : [];
if (!busybox) console.log('skip the lines of a shell (no busybox here)');
if (!chosen.length && !lines.length) throw new Error('no such program');
const root = new FileTree();
root.directory('/tmp', 0o1777);
root.directory('/root', 0o700);
for (const {name, build} of chosen) {
  build(join(OUT, name));
  root.put(`/bin/${name}`, readFileSync(join(OUT, name)), 0o755);
}
const bin = join(OUT, 'applets');
if (lines.length) {
  mkdirSync(bin);
  root.put('/applets/busybox', readFileSync(busybox), 0o755);
  for (const name of APPLETS) { symlinkSync(busybox, join(bin, name)); root.symlink(`/applets/${name}`, 'busybox'); }
}

let said: Uint8Array[] = [], errors: Uint8Array[] = [];
const guest = await startGuest(buildMachine(), root, {output(bytes) { said.push(bytes); }, errors(bytes) { errors.push(bytes); }});
const env = ['PATH=/applets:/bin', 'HOME=/root'];
let failed = 0;
/** One program's two runs, the native one ended. */
async function same(name: string, argv: string[], native: SpawnSyncReturns<Buffer>) {
  said = [], errors = [];
  const started = performance.now(), run = guest.run({argv, env, cwd: '/tmp', terminal: false});
  await guest.ready();
  guest.end();
  const late = setTimeout(() => { errors.push(Buffer.from('ended: it ran for longer than it may\n')); guest.signal(9); }, 20_000);
  const status = await run.finally(() => clearTimeout(late));
  const exit = status & 0x7f ? signals[status & 0x7f] : status >> 8, expected = native.status ?? native.signal;
  const output = Buffer.concat(said);
  if (exit === expected && output.equals(native.stdout)) { console.log(`ok   ${name} (${Math.round(performance.now() - started)} ms)`); return; }
  failed++;
  console.log(`FAIL ${name} (exit ${expected} natively, ${exit} in the machine)`);
  const [a, b] = [native.stdout, output].map(bytes => bytes.toString('latin1').split('\n')), at = a!.findIndex((line, i) => line !== b![i]);
  if (at >= 0) console.log(`  natively: ${a![at]}\n  machine:  ${b![at]}`);
  if (errors.length) console.log(`  ${Buffer.concat(errors).toString().split('\n').slice(0, 5).join('\n  ')}`);
}
for (const {name, source} of chosen) {
  const path = join(OUT, name);
  // What asks for root's rights has them in the guest, and natively where they can be had without a word.
  const root = /muk: (?:raw sockets|root)/.test(readFileSync(source, 'utf8')) && process.getuid!() !== 0;
  if (root && spawnSync('sudo', ['-n', 'true']).status !== 0) { console.log(`skip ${name} (it wants root natively)`); continue; }
  await same(name, [`/bin/${name}`, ...ARGS], spawnSync(root ? 'sudo' : path, root ? ['-n', path, ...ARGS] : ARGS, {maxBuffer: 1 << 28}));
}
for (const [name, line] of lines) {
  await same(name, ['/applets/sh', '-c', line], spawnSync(join(bin, 'sh'), ['-c', line], {env: {PATH: bin, HOME: '/root'}, maxBuffer: 1 << 28}));
}
await guest.close();
process.exitCode = failed ? 1 : 0;
