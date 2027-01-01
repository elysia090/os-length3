// A root's machine, started and used once, saved beside the root: a page goes on from there. What Linux does to
// start, and the translation of what every shell runs first, are then done once per release and not once per visit.
//
//   node ricebox/distribution/deployment/warm.ts WEB [--shell PROGRAM ARGUMENT...]
//
// WEB is a web root with its machine, in its index or beside it. Writes warm.json and its two blobs. A saved machine
// that is of this machine and this shell already stays as it is.
import {existsSync, readFileSync, renameSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {putBlob} from '../build/machine.ts';
import {readMachine, readWarm, WARM, warmOf, type MachineAssets, type WarmAssets} from '../format/machine.ts';
import {BOX} from '../runtime/guest/box.ts';
import type {SavedGuest} from '../runtime/guest/machine.ts';
import {bundle} from './bundle.ts';
import {distributionTree, startGuest} from './guest.ts';
import {openDistribution} from './local.ts';

const ENV = ['HOME=/root', 'PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin', 'LANG=C.UTF-8', 'TERM=xterm-256color', 'HISTFILE='];
/** What is typed: a command of the shell's own, then one it starts. */
const TYPED = 'echo\nls /\nexit\n';
/** Shells run before it is saved. More of them translate more, but a browser compiles what was translated anew at
 * each visit: with ten, and all that ever repeats in them, a shell started slower than with three. */
const SHELLS = 3;

async function warm(opened: ReturnType<typeof openDistribution>, shell: readonly string[]): Promise<SavedGuest> {
  const machine = opened.machine(), root = distributionTree(opened), decoder = new TextDecoder();
  root.put(`${BOX}/muk`, machine.muk, 0o755);
  root.put(`${BOX}/config.json`, new TextEncoder().encode(bundle('/', shell, ENV, {terminal: true})));
  let said = '';
  const hear = (bytes: Uint8Array) => { said += decoder.decode(bytes, {stream: true}); };
  const guest = await startGuest(machine, root, {output: hear, errors: hear});
  try {
    for (let n = 0; n < SHELLS; n++) {
      const socket = `${BOX}/terminal`;
      const ended = guest.run({argv: [`${BOX}/muk`, 'run', '--console-socket', socket, '--lend', '/', '--ids', '0-0', '-b', BOX, 'box'], socket});
      guest.input(new TextEncoder().encode(TYPED));
      const status = await ended;
      if (status) throw new Error(`ricebox: ${shell.join(' ')} ended with ${status} in the machine to be saved\n${said.slice(-2000)}`);
    }
    return await guest.save();
  } finally { await guest.close(); }
}

/** Save the machine of the web root at `web` beside it, after it has run `shell`. */
export async function warmRoot(web: string, shell: readonly string[] = ['/bin/sh', '-i']): Promise<WarmAssets> {
  const json = (name: string) => JSON.parse(readFileSync(join(web, name), 'utf8'));
  const opened = openDistribution(web), file = join(web, WARM);
  try {
    const assets: MachineAssets = readMachine(opened.index.machine ?? json('machine.json')), key = JSON.stringify(shell);
    const before = existsSync(file) ? json(WARM) as WarmAssets & {shell?: string} : null;
    if (before?.shell === key && JSON.stringify(before.of) === JSON.stringify(warmOf(assets))
      && existsSync(join(web, before.state.path)) && existsSync(join(web, before.code.path))) return readWarm(before, assets);
    const {state, code, handles} = await warm(opened, shell);
    const made = readWarm({of: warmOf(assets), state: putBlob(web, state), code: putBlob(web, code), handles}, assets);
    writeFileSync(`${file}.new`, `${JSON.stringify({...made, shell: key})}\n`);
    renameSync(`${file}.new`, file);
    for (const old of before ? [before.state, before.code] : [])
      if (old.path !== made.state.path && old.path !== made.code.path) rmSync(join(web, old.path), {force: true});
    return made;
  } finally { opened.close(); }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [web, flag, ...shell] = process.argv.slice(2);
  if (!web || (flag !== undefined && (flag !== '--shell' || !shell.length))) throw new Error('Usage: warm.ts WEB_ROOT [--shell PROGRAM ARGUMENT...]');
  const {state, code} = await warmRoot(resolve(web), flag ? shell : undefined);
  for (const [name, {path, size, bytes}] of Object.entries({state, code})) console.log(`${name}: ${path} (${size} bytes, ${bytes} unpacked)`);
}
