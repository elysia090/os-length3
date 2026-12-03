// Stable relative paths within any staged browser site. These names do not
// imply immutable HTTP caching: the site stages a worker and its children together.
export const workerAssets = 'ricebox-js/';
export const publishedWorkerDirectory = workerAssets + 'distribution/runtime/';
export const publishedWorkerPath = publishedWorkerDirectory + 'published-worker.js';
export const publishedCpuPath = workerAssets + 'sods/runtime/linux/cpu.js';

/** Private npm package files (never exposed under these names by a site). */
export const packedWorker = 'distribution/runtime/published-worker.bundle.js';
export const packedWorkerManifest = 'distribution/deployment/published-worker.json';
export const cpuModulePath = /^ricebox-js\/sods\/runtime(?:\/[a-z0-9-]+)*\/[a-z0-9.-]+\.js$/;
