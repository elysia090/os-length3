import {parentPort,workerData} from 'node:worker_threads';
import {openUserspace,startUserspace} from '../../userspace.mjs';
const image=(await openUserspace(workerData.compiler))(workerData.elf);
const stop=await startUserspace(image,{argv:['guest'],randomBytes:new Uint8Array(16)});
parentPort.postMessage({first:stop.number,image:image.bytes});
