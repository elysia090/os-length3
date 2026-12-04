// A staged site has one published Worker URL regardless of who embeds Prompt.
// A system capsule fills that slot with the system-only owner at build time.
export const systemManifestPath = 'ricebox/system/release.json';
export const packedSystemWorker = 'distribution/runtime/prompt-system-worker.bundle.js';
export const packedSystemWorkerPin = 'distribution/runtime/prompt-system-worker.bundle.sha256';
export const systemActivationElement = 'ricebox-system-activation';
export const systemProfile = 'linux-system-v1';

export interface SystemPromptActivation {
  type: 'activate';
  releaseSha256: string;
  cols: number;
  rows: number;
  workspace?: true;
}
