import type {CompilerInput, ProcessInput, SourceOptions} from './contracts.ts';
import type {UserImage, UserTranslator} from '../../userspace.d.mts';
export type {ProcessInput, UserImage, UserTranslator, UserMemory, Syscall, UserStop} from '../../userspace.d.mts';

/** A Linux owner supplies its namespace and handles each call of an admitted ELF. */
import {createImageCompiler} from './index.ts';
import {externalImage,startExternalImage} from './image.ts';

export async function openUserspace(compiler: CompilerInput): Promise<UserTranslator> {
  const translate = await createImageCompiler(compiler);
  return (elf: Uint8Array, options: SourceOptions = {}) => {
    if (options.files !== undefined) throw new TypeError('the external process owner supplies its namespace');
    return externalImage(translate(elf,options));
  };
}
export function startUserspace(image: UserImage, options: ProcessInput = {}) {
  return startExternalImage(image,options);
}
export {openMapped} from './mapped.ts';
