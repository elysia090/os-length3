import {fileURLToPath} from 'node:url';
import {expect, test} from '@playwright/test';
import {build} from 'esbuild';

test('the last lines are painted before the Prompt shows its exit status', async ({page}) => {
  const source = fileURLToPath(new URL('../../app/pages/bench/prompt/output.ts', import.meta.url));
  const script = await build({
    stdin: {contents: `
      import {Output} from ${JSON.stringify(source)};
      const out = new Output();
      document.body.append(out.element);
      out.print('first line\\n');
      out.print('last line\\n');
      // Repeated output alone is still batched; it has not reached the DOM in this turn.
      if (out.element.textContent) throw new Error('The Prompt drew stdout before the next frame');
      // The Worker can deliver the buffered tail and exit before a drawing frame.
      const status = document.createElement('div');
      status.className = 'term-end';
      status.textContent = 'Exited with code 37';
      out.ended(status);
    `, loader: 'ts', resolveDir: process.cwd()},
    bundle: true, platform: 'browser', write: false,
  });
  await page.setContent('<body></body>');
  await page.addScriptTag({content: script.outputFiles[0]!.text});
  const out = page.locator('.term-out');
  await expect(out.locator('.term-lines')).toHaveText('first line last line');
  await expect(out.locator(':scope > :last-child')).toHaveText('Exited with code 37');
});
