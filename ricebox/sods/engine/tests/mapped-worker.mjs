import {parentPort,workerData} from 'node:worker_threads';
import {openMapped} from '../../userspace.mjs';
import {mappedSpace,complete} from './mapped-support.mjs';
const cpu=await openMapped(workerData.compiler),{space,entry,stack}=mappedSpace(workerData.elf);
const result=await complete(cpu(space,{entry,stack}));
parentPort.postMessage({status:result.status,stdout:Buffer.concat(result.streams[0]),stderr:Buffer.concat(result.streams[1])});
