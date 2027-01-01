// The machine of this tree for a guest without a distribution: the fixtures' programs are all of its root.
import {buildMachine} from '../../../../../distribution/build/machine.ts';
import {PARTS} from '../../../../../distribution/format/machine.ts';
import type {Ready} from '../../../../../distribution/runtime/guest/guest.worker.ts';

export const emptyRoot: Ready['root'] = {index: {codec: 'zstd', packs: [], dirs: [], links: [], files: []}, url: 'file:///'};
/** What a guest Worker is made ready with. */
export async function machineReady(): Promise<Ready> {
  const {compiler, decoder, muk, kernel, init} = buildMachine();
  return {type: 'ready', root: emptyRoot, machine: {decoder, muk, start: {kernel, init}, compiler: await WebAssembly.compile(compiler as BufferSource)}};
}
/** Its parts by name, for a page to be served. */
export const machineFiles = (): [name: string, bytes: Uint8Array][] => { const machine = buildMachine(); return PARTS.map(name => [name, machine[name]]); };
