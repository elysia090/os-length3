import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {expect, test} from './fixtures.ts';

test.use({storageState: async ({helloC}, use) => { await use(helloC); }});

test('pinned GCC keeps the Cozaic reference contract in Forge Prompt', async ({app}) => {
  const scriptPath = process.env.WHY_COMPILER_CONTRACT;
  const baselinePath = process.env.WHY_COMPILER_NATIVE_LOG;
  test.skip(!scriptPath || !baselinePath, 'manual release parity fixture');
  test.setTimeout(300_000);
  const source = readFileSync(scriptPath!).toString('base64');
  const digest = createHash('sha256').update(readFileSync(baselinePath!)).digest('hex');
  await app.newRepo.openInForge();
  await app.forge.startPrompt('hello');
  for (let i = 0; i < 3; i++) {
    const dir = '/tmp/cozaic-contract-' + i;
    const command = `mkdir -p ${dir} && cd ${dir} && printf %s '${source}' | base64 -d > contract.sh && (/bin/sh contract.sh > output; rc=$?; cat output; sha256sum output | cut -d ' ' -f1 | while read hash; do printf '\\nCOMPAT-%s=%s;%s\\n' ${i} "$rc" "$hash"; done)`;
    const started = performance.now();
    await app.forge.run(command);
    // The id and digest must originate in this run; the entered command contains neither the
    // rendered marker nor the expected hash. Permit terminal wrapping anywhere in the marker.
    const want = [...`COMPAT-${i}=0;${digest}`].join('\\s*');
    await expect(app.forge.prompt).toContainText(new RegExp(want), {timeout: 120_000});
    console.log(`pinned Chrome Forge Prompt, pass ${i + 1}: ${(performance.now() - started).toFixed(1)} ms`);
  }
});
