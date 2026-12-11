import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash, randomBytes} from 'node:crypto';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';

import {instantiate, open} from '../../src/engine.mjs';

const pins = {
  bash: 'b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f',
  busybox: '5b10f1705ad5250b74aa56548d72263db52c9737061db005c8186c8c295e4d63',
  grants: '49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23',
};
const paths = {
  bash: process.env.SODS_BASH_ELF,
  busybox: process.env.SODS_BUSYBOX_ELF,
  grants: process.env.SODS_INPUT_GRANTS,
};
const inputs = {};
for (const [name, path] of Object.entries(paths)) {
  if (!path) throw new Error(`missing explicit input path for ${name}`);
  inputs[name] = await readFile(path);
  assert.equal(
      createHash('sha256').update(inputs[name]).digest('hex'), pins[name],
      `${name} input identity`);
}
const module = await open(await readFile(process.env.SODS_WASM));
const grants = JSON.parse(inputs.grants);
const command = String.raw`printf '%s\n' "$1"; printf 'err:%s\n' "$1" >&2; printf 'post:%s\n' "$1"; exit 37`;
assert.equal(Buffer.byteLength(command), 80);

for (const name of ['bash', 'busybox']) {
  test(`unmodified ${name} runs a fresh command and restores both output streams`, async t => {
    const output = [[], []];
    const runner = instantiate(module, (fd, bytes) => {
      assert(fd === 1 || fd === 2);
      output[fd - 1].push(Buffer.from(bytes));
      return bytes.length;
    });
    for (let owner = 0; owner < 2; owner++) {
      output[0] = [];
      output[1] = [];
      const nonce = randomBytes(12).toString('hex');
      const argv = name === 'bash' ?
          ['bash', '--noprofile', '--norc', '-c', command, 'sh', nonce] :
          ['busybox', 'sh', '-c', command, 'sh', nonce];
      const native =
          spawnSync(paths[name], argv.slice(1), {argv0: argv[0], env: {}, timeout: 3000});
      assert.equal(native.error, undefined);
      assert.equal(native.signal, null);
      assert.equal(native.status, 37);
      assert.equal(native.stdout.toString(), `${nonce}
post:${nonce}
`);
      assert.equal(native.stderr.toString(), `err:${nonce}
`);
      runner.load(inputs[name], {argv, env: []});
      for (const grant of grants) {
        const file = grant.bytes !== undefined || grant.size !== undefined;
        const bytes = grant.bytes !== undefined ? Uint8Array.from(grant.bytes) :
            grant.path === '/usr/bin/bash'      ? inputs.bash :
                                                  new Uint8Array();
        if (grant.size !== undefined) assert.equal(bytes.length, grant.size);
        runner.grant(grant.path, (file ? 0o100000 : 0o40000) | grant.mode, bytes);
      }
      let stop;
      for (let turns = 0; turns < 2000; turns++) {
        stop = runner.run(8192);
        if (stop.code === 6) {
          assert.equal(await runner.compilePending(), true);
          continue;
        }
        if (stop.code !== 0) break;
      }
      assert.equal(
          stop.code, 1,
          `stopped at ${stop.pc.toString(16)} (${stop.code}), work=${
              String(runner.work().retired)}, rax=${runner.register(0)}, args=${
                  [7, 6, 2, 10].map(i => runner.register(i))}`);
      assert.equal(stop.exit, native.status);
      assert.deepEqual(Buffer.concat(output[0]), native.stdout);
      assert.deepEqual(Buffer.concat(output[1]), native.stderr);
      t.diagnostic(JSON.stringify({
        owner,
        sha256: pins[name],
        stdout: native.stdout.length,
        stderr: native.stderr.length,
        ...Object.fromEntries(Object.entries(runner.work()).map(([k, v]) => [k, String(v)]))
      }));
    }
  });
}
