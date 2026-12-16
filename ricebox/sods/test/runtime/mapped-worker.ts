import {workerFixture} from './worker-input.ts';
import {openMapped} from '../../src/sdk/userspace.ts';
import {mappedSpace,complete} from './mapped-support.ts';
const input=workerFixture();
const cpu=await openMapped(input.compiler),{space,entry,stack}=mappedSpace(input.elf);
const result=await complete(cpu(space,{entry,stack}));
input.port.postMessage({status:result.status,stdout:Buffer.concat(result.streams[0]),stderr:Buffer.concat(result.streams[1])});
