import assert from 'node:assert/strict';
import {workerFixture} from './worker-input.ts';
import {openUserspace,startUserspace} from '../../src/sdk/userspace.ts';
const input=workerFixture();
const image=(await openUserspace(input.compiler))(input.elf);
const stop=await startUserspace(image,{argv:['guest'],randomBytes:new Uint8Array(16)});
assert.equal(stop.kind,'syscall');
input.port.postMessage({first:stop.number,image:image.bytes});
