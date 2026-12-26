import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdir, readFile, writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {machineFiles} from '../support/machine.ts';

const [output, elf, shell] = process.argv.slice(2);
assert.ok(output && elf, 'usage: stage.ts NEW_DIR WAYLAND_TEST_ELF [STATIC_BUSYBOX]');
const target = join(output, 'fixture');
await mkdir(output);
await mkdir(target);
const manifest: Record<string, [name: string, sha256: string]> = {};
async function add(key: string, name: string, contents: Uint8Array) {
  assert.ok(contents.length);
  manifest[key] = [name, createHash('sha256').update(contents).digest('hex')];
  await writeFile(join(target, name), contents, {flag: 'wx'});
}
for (const [name, bytes] of machineFiles()) await add(name, name, bytes);
await add('elf', 'wayland-presenter', await readFile(elf));
if (shell) await add('shell', 'busybox', await readFile(shell));
const alpha = process.env.EVERYDAY_ALPHA_ELF;
if (alpha) await add('alpha', 'wayland-alpha-presenter', await readFile(alpha));
await writeFile(join(target, 'pins.json'), JSON.stringify(manifest), {flag: 'wx'});
