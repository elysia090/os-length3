// Each test supplies a new stand-in for a real module Worker's own realm.
// Cache-busting only worker.ts now leaves its guest-worker.ts state shared.
export async function freshGuest(label: string): Promise<void> {
  const entry = new URL('../guest-worker.ts', import.meta.url);
  entry.searchParams.set('test', label);
  const {serveGuest} = await import(entry.href) as typeof import('../guest-worker.ts');
  serveGuest();
}
