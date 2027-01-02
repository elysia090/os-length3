// Where a staged site has its Linux capsule and the Worker that runs it.
export const systemManifestPath = 'ricebox/system/release.json';
export const packedSystemWorker = 'distribution/runtime/prompt-system-worker.bundle.js';
export const packedSystemWorkerPin = 'distribution/runtime/prompt-system-worker.bundle.sha256';
/** Where every staged site has the browser's modules, and the one Worker of a system site. */
export const workerAssets = 'ricebox-js/';
export const systemWorkerPath = workerAssets + 'distribution/runtime/system-worker.js';
export const systemActivationElement = 'ricebox-system-activation';
export const systemProfile = 'linux-system-v2';

/** Final Linux wait values within the unsigned 16-bit wire domain. */
export function waitStatus(status: number): boolean {
  const low = status & 127;
  return low === 0 ? (status & 255) === 0 : status <= 255 && low <= 64;
}

export interface SystemPromptActivation {
  type: 'activate';
  releaseSha256: string;
  cols: number;
  rows: number;
  workspace?: true;
}
