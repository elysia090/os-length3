// A stock amd64 Debian bzImage and the unchanged, reproduced Sods C pair.
// This fixture stops at a decompressor message, before Linux init uses its
// intentionally empty deterministic newc archive. It is not a Debian distro.
import {createHash} from 'node:crypto';
import {mkdir, readFile, writeFile} from 'node:fs/promises';
import {resolve} from 'node:path';

const [bzImage, rebuilt, directory] = process.argv.slice(2);
if (!directory) throw new Error('Usage: node stage-stock.mjs DEBIAN_BZIMAGE REBUILT_MODULES FRESH_DIRECTORY');
const digest = value => createHash('sha256').update(value).digest('hex');
async function exact(file, pin) {
  const bytes = await readFile(file);
  if (digest(bytes) !== pin) throw new Error('Input SHA-256 mismatch: ' + file);
  return bytes;
}
// newc's empty archive: an ordinary trailer record, no guest program.
const trailer = Buffer.from('070701' + [0,0,0,0,1,0,0,0,0,0,0,11,0]
  .map(word => word.toString(16).padStart(8,'0')).join('') + 'TRAILER!!!\0');
const initramfs = Buffer.concat([trailer, Buffer.alloc((4-trailer.length%4)%4)]);
const inputs = {
  kernel: await exact(bzImage, '14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed'),
  initramfs,
  vm: await exact(resolve(rebuilt,'vm.object'), '4a14da3a861d5b877a77db9334e2db20baf19eb06b5d43310e75e16703a9dccc'),
  compiler: await exact(resolve(rebuilt,'compiler.object'), '263e444dc64d0cd93a52a9413e1046e9379ae5ad8a7900c87129b8289849e565'),
};
await mkdir(directory);
const chunkBytes = 65536;
const objects = {system: null};
for (const [name, bytes] of Object.entries(inputs)) {
  const chunks = [];
  for (let i=0; i<bytes.length; i+=chunkBytes) chunks.push(digest(bytes.subarray(i,i+chunkBytes)));
  const file = name+'.object';
  objects[name] = {file, bytes: bytes.length, sha256: digest(bytes), chunkBytes, chunks};
  await writeFile(resolve(directory,file),bytes,{flag:'wx'});
}
const manifest = JSON.stringify({
  format:'linux-release-v1',cpu:'x86-64-v2',ramBytes:536870912,
  command:'rdinit=/init console=ttyS0,115200 earlyprintk=serial nokaslr noapic mitigations=off panic=-1',
  objects,
}) + '\n';
await writeFile(resolve(directory,'release.json'),manifest,{flag:'wx'});
console.log(digest(manifest));
