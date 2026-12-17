import {exercise} from './busybox-files.mjs';
export function serveFileWitness(sdk) {
  self.onmessage = async ({data: {compiler, elf, input}}) => {
    try { self.postMessage({result:await exercise(sdk,compiler,elf,input)}); }
    catch (cause) { self.postMessage({error:String(cause?.stack ?? cause)}); }
  };
}
