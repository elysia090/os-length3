/** The places on the desk, in the order of their tabs, and Remote, the folder beside them where the repos are kept. */
export const PLACE_PAGES = ['home', 'forge', 'git', 'server', 'inbox', 'runtime'] as const;
export type PlacePage = typeof PLACE_PAGES[number];
export type PurposeId = PlacePage | 'remote';

/** Each place's name, the same in every language. */
const LABELS: Record<PurposeId, string> = {home: 'Home', forge: 'Forge', git: 'Git', server: 'Server', inbox: 'Inbox', runtime: 'Runtime', remote: 'Remote'};
export const placeName = (id: PurposeId): string => LABELS[id];

/** The place beside `id` in the row, if there is one that way. */
export function placeStep(id: PurposeId, direction: -1 | 1): PlacePage | null {
  const at = PLACE_PAGES.findIndex((page) => page === id);
  return at < 0 ? null : PLACE_PAGES[at + direction] ?? null;
}

/** A stored place is a convenience only: anything unknown is Home. */
export const restorePlace = (stored: unknown): PurposeId =>
  typeof stored === 'string' && Object.hasOwn(LABELS, stored) ? stored as PurposeId : 'home';
