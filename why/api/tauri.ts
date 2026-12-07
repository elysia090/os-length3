// The desktop app's window onto its host: Tauri's API, which only the app has. The web's build takes
// tauri.web.ts in its place (vite.config.ts), so it carries none of it.

import type {EventCallback, UnlistenFn} from '@tauri-apps/api/event';
import {t} from '../text/i18n.ts';

// All calls await the same import, keeping registration order when input and Ctrl-C
// are dispatched in one page turn. The web build aliases this module away.
let core: Promise<typeof import('@tauri-apps/api/core')> | undefined;
const desktopCore = () => core ??= import('@tauri-apps/api/core');

/** A command of the app's (desktop), by name. */
export const invoke = async <T>(command: string, args: Record<string, unknown> = {}): Promise<T> =>
  (await desktopCore()).invoke<T>(command, args);

/** Hear an event the app emits; returns how to stop. */
export const listen = async <T>(event: string, fn: EventCallback<T>): Promise<UnlistenFn> =>
  (await import('@tauri-apps/api/event')).listen<T>(event, fn);

/** Name the app's window as the page is named. */
export const setWindowTitle = async (title: string): Promise<void> =>
  (await import('@tauri-apps/api/window')).getCurrentWindow().setTitle(title);


export interface InputRefusal {
  kind: 'tooLarge' | 'full' | 'interrupted' | 'ended' | 'write';
  message: string;
  written: number;
}

// The IPC reply is admission, not delivery. The one-shot channel reports completion
// without moving admission off the ordered window thread.
export async function writePromptInput(id: number, text: string): Promise<void> {
  const limit = 1 << 20;
  if (text.length > limit || text.length > limit / 3 && new TextEncoder().encode(text).length > limit) {
    throw {kind: 'tooLarge', message: t('Paste at most 1 MiB at a time'), written: 0} satisfies InputRefusal;
  }
  const {Channel, invoke} = await desktopCore();
  const done = new Channel<InputRefusal | null>();
  const written = new Promise<InputRefusal | null>(resolve => { done.onmessage = resolve; });
  await invoke<void>('prompt_input', {id, text, done});
  const error = await written;
  if (error) throw error;
}
