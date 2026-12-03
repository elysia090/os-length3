import {publishedWorkerDirectory} from '../format/worker-route.ts';
export {publishedWorkerPath} from '../format/worker-route.ts';

/** Start the common staged browser owner. No source, blob or legacy fallback. */
export function stagedPublishedWorker(site: URL): Worker {
  if (site.origin !== location.origin || !/^https?:$/.test(site.protocol) ||
      site.username || site.password || site.search || site.hash || !site.pathname.endsWith('/')) {
    throw new Error('Invalid published Worker site');
  }
  // A literal child relative to the staged directory, not this module's URL.
  // This also prevents an embedding application's bundler emitting a second Worker.
  return new Worker(new URL('./published-worker.js', new URL(publishedWorkerDirectory, site)), {type: 'module'});
}
