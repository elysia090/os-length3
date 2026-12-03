/// <reference types="vite/client" />
// Vite selects this entry only for a web build with a verified root.
import type {PublishedActivation} from '../../ricebox/distribution/format/activation.ts';
import {createAssetCache} from '../../ricebox/distribution/runtime/asset-cache.ts';
import {publishedDirectory} from '../../ricebox/distribution/runtime/indexed-browser.ts';
import {stagedPublishedWorker} from '../../ricebox/distribution/runtime/staged-worker.ts';
import type {BrowserRoot, IndexedRoot} from './browser-root.ts';

declare const __WHY_WEBROOT_LAUNCH__: PublishedActivation;
const site = new URL(import.meta.env.BASE_URL, location.href);
const base = new URL('webroot/', site).href, activation = __WHY_WEBROOT_LAUNCH__;
let directory: ReturnType<typeof publishedDirectory> | undefined;
const open = () => directory ??= publishedDirectory(activation, base);
const indexed: IndexedRoot = {kind: 'indexed', base, activation, worker: () => stagedPublishedWorker(site),
  list: async path => (await open()).list(path)};
export const browserRoot = (): BrowserRoot => indexed;
export const about = async () => (await open()).release;
export const keptWebroot = () => createAssetCache({base, usedKey: '', inlineCheck: true}).keptWebroot();
