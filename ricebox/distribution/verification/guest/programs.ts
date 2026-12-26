// Programs that use one part of Linux or of the processor each (programs/), built here, run natively and in the
// machine: both must say the same and end the same.
//
//   node ricebox/distribution/verification/guest/programs.ts [NAME]...
//
// CC (musl-gcc, else cc) makes the C ones; the Rust and Go ones run where rustc has the musl target and Go is there.
import {spawnSync} from 'node:child_process';
import {mkdirSync, readFileSync, readdirSync, rmSync} from 'node:fs';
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
const programs: Program[] = [];
for (const file of readdirSync(HERE).sort()) {
  const {name, ext} = parse(file), source = join(HERE, file);
  if (!(ext in makers)) continue;
  const make = makers[ext];
  if (make) programs.push({name, source, build: make(source)}); else console.log(`skip ${name} (nothing here makes ${ext})`);
}
// The filter muk puts over every box, set and tried by muk's own check of it.
const filter = join(RICEBOX, 'muk/test/filter.c');
programs.push({name: 'muk-filter', source: filter, build: out => succeeds('sh', [join(RICEBOX, 'toolchain/build.sh'), filter, out])});

rmSync(OUT, {recursive: true, force: true});
mkdirSync(OUT, {recursive: true});
const chosen = programs.filter(({name}) => !only.length || only.includes(name));
if (!chosen.length) throw new Error('no such program');
const root = new FileTree();
root.directory('/tmp', 0o1777);
root.directory('/root', 0o700);
for (const {name, build} of chosen) {
  build(join(OUT, name));
  root.put(`/bin/${name}`, readFileSync(join(OUT, name)), 0o755);
}

let said: Uint8Array[] = [], errors: Uint8Array[] = [];
const guest = await startGuest(buildMachine(), root, {output(bytes) { said.push(bytes); }, errors(bytes) { errors.push(bytes); }});
const env = ['PATH=/bin', 'HOME=/root'];
let failed = 0;
for (const {name, source} of chosen) {
  const path = join(OUT, name);
  // What asks for root's rights has them in the guest, and natively where they can be had without a word.
  const root = /muk: (?:raw sockets|root)/.test(readFileSync(source, 'utf8')) && process.getuid!() !== 0;
  if (root && spawnSync('sudo', ['-n', 'true']).status !== 0) { console.log(`skip ${name} (it wants root natively)`); continue; }
  const native = spawnSync(root ? 'sudo' : path, root ? ['-n', path, ...ARGS] : ARGS, {maxBuffer: 1 << 28});
  said = [], errors = [];
  const started = performance.now(), run = guest.run({argv: [`/bin/${name}`, ...ARGS], env, cwd: '/tmp', terminal: false});
  await guest.ready();
  guest.end();
  const late = setTimeout(() => { errors.push(Buffer.from('ended: it ran for longer than it may\n')); guest.signal(9); }, 20_000);
  const status = await run.finally(() => clearTimeout(late));
  const exit = status & 0x7f ? signals[status & 0x7f] : status >> 8, expected = native.status ?? native.signal;
  const output = Buffer.concat(said);
  if (exit === expected && output.equals(native.stdout)) { console.log(`ok   ${name} (${Math.round(performance.now() - started)} ms)`); continue; }
  failed++;
  console.log(`FAIL ${name} (exit ${expected} natively, ${exit} in the machine)`);
  const [a, b] = [native.stdout, output].map(bytes => bytes.toString('latin1').split('\n')), at = a!.findIndex((line, i) => line !== b![i]);
  if (at >= 0) console.log(`  natively: ${a![at]}\n  machine:  ${b![at]}`);
  if (errors.length) console.log(`  ${Buffer.concat(errors).toString().split('\n').slice(0, 5).join('\n  ')}`);
}
await guest.close();
process.exitCode = failed ? 1 : 0;
