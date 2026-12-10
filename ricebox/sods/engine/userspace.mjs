/** External process services use the same Rust CPU and checked guest pages. */
import {open} from './src/index.mjs';
import {instantiate} from './src/engine.mjs';
import {recordWork,recordCompilation} from './src/work.mjs';
import {imageState} from './src/image.mjs';

const accepted = new WeakMap();
export async function openUserspace(compiler) {
  const translate = await open(compiler);
  return (elf, options = {}) => {
    if (options.files !== undefined) throw new TypeError('the external process owner supplies its namespace');
    const image = translate(elf,options);
    const user = Object.freeze({profile:'userspace',get bytes() { return image.bytes; },
      work:image.work,module() { return image.module(); }});
    accepted.set(user,imageState(image));
    return user;
  };
}
export async function startUserspace(image, options = {}) {
  if (!accepted.has(image)) throw new TypeError('expected an owned userspace image');
  const engine = instantiate(await image.module(), () => {
    throw new Error('the external process owner must receive every syscall');
  }, {}, accepted.get(image).learning, ()=>recordCompilation(image.work));
  engine.start(options);
  engine.compileEntries();
  engine.externalCalls();
  const record = recordWork(image.work,engine);
  function next() {
    for (;;) {
      const stop = engine.run(8192);
      if (stop.code === 0) continue;
      record();
      if (stop.code === 10) return engine.syscall(next);
      if (stop.code === 1) {engine.releaseLearning();return Object.freeze({kind:'exit',status:stop.exit});}
      if (stop.code === 6) {
        let current = true;
        return Object.freeze({kind:'need-code',pc:stop.pc,async resume() {
          if (!current) throw new Error('compilation request already consumed');
          current = false;
          await engine.compilePending();
          return next();
        }});
      }
      throw new WebAssembly.RuntimeError(`guest execution stopped (${stop.code}) at 0x${stop.pc.toString(16)}`);
    }
  }
  return next();
}

export {openMapped} from './src/mapped.mjs';
