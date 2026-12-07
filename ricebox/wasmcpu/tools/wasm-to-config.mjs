import { readFileSync, writeFileSync } from 'node:fs';
import { configHex, loadProfile, ProfileError } from './profile.mjs';

const [input, output, ...extra] = process.argv.slice(2);
if (!input || extra.length) {
  process.stderr.write('usage: node tools/wasm-to-config.mjs IN.wasm [OUT.hex]\n');
  process.exitCode = 2;
} else {
  try {
    const hex = configHex(loadProfile(readFileSync(input)));
    if (output) writeFileSync(output, hex);
    else process.stdout.write(hex);
  } catch (e) {
    process.stderr.write((e instanceof ProfileError ? e.kind + ': ' : '') + e.message + '\n');
    process.exitCode = 1;
  }
}
