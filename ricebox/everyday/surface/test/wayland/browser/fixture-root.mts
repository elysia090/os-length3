import {createRoot} from 'ricebox';

const PARTS = ['compiler', 'decoder', 'kernel', 'init', 'muk'] as const;
/** The machine's parts as the fixture serves them, for guests with no distribution: their programs are all of their root.
 * Each call of what is returned starts one machine in a Worker of its own, which is ended by terminating it. */
export async function fixtureRoot(part: (name: (typeof PARTS)[number]) => Promise<Uint8Array>): Promise<() => Worker> {
  const [compiler, decoder, kernel, init, muk] = await Promise.all(PARTS.map(part));
  const machine = {compiler: await WebAssembly.compile(compiler! as BufferSource), decoder: decoder!, muk: muk!,
    start: {kernel: kernel!, init: init!}};
  const root = createRoot({base: '/fixture/', usedKey: 'everyday-proof-used', message: key => key,
    missing: () => 'No default root', errorText: String});
  return () => root.worker({root: {index: {codec: 'zstd', packs: [], dirs: [], links: [], files: []}, url: location.href}, machine});
}
