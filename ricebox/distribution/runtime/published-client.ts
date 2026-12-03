/** A launch owner for a staged published generation, not a prepared payload Worker. */
export const publishedWorker = (): Worker => new Worker(new URL('./published-worker.ts', import.meta.url), {type: 'module'});
export type {ActivationStart} from './guest-worker.ts';
