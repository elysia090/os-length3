import {parentPort,workerData} from 'node:worker_threads';
import {verifyCatalogRaw} from './catalog-raw-cases.mjs';
const result=await verifyCatalogRaw(workerData.compiler,workerData.fixtures,()=>new Promise(resolve=>{
 parentPort.once('message',message=>{if(message!=='stop')throw Error('expected real Stop');resolve();});parentPort.postMessage({kind:'prepared'});
}));
parentPort.postMessage({kind:'result',result});parentPort.close();
