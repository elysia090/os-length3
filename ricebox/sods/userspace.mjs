/** A Linux owner supplies its namespace and handles each call of an admitted ELF. */
import {createImageCompiler} from './src/index.mjs';
import {externalImage,startExternalImage} from './src/image.mjs';

export async function openUserspace(compiler) {
  const translate = await createImageCompiler(compiler);
  return (elf, options = {}) => {
    if (options.files !== undefined) throw new TypeError('the external process owner supplies its namespace');
    return externalImage(translate(elf,options));
  };
}
export function startUserspace(image, options = {}) {
  return startExternalImage(image,options);
}
export {openMapped} from './src/mapped.mjs';
