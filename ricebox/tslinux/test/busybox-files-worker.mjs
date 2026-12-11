import {exercise} from './busybox-files.mjs';
self.onmessage = async ({data: {compiler, elf, input}}) => {
  try { self.postMessage({result:await exercise(compiler,elf,input)}); }
  catch (cause) { self.postMessage({error:String(cause?.stack ?? cause)}); }
};
