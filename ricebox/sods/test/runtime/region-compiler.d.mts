import type {TestContext} from 'node:test';
type Replace = (bytes: Uint8Array<ArrayBuffer>) => WebAssembly.Module | Promise<WebAssembly.Module>;
export function interceptRegions(replace: Replace): () => void;
export function mockRegions(t: TestContext, replace?: Replace): {callCount(): number; restore(): void};
