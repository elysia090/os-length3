import {allSessions, watchPromptOwners, type Prompt} from '../prompt/sessions.ts';

// A run that ended while its Prompt was out of sight: Forge's tab has a dot until it is looked at.

const heard = new Map<Prompt, {stop: () => void; last: unknown}>(), unseen = new Set<Prompt>(), told = new Set<() => void>();
const seen = (p: Prompt) => p.element.isConnected && p.element.getClientRects().length > 0 && !document.hidden;
const tell = () => { for (const f of told) f(); };

function look() {
  const now = new Set(allSessions().map(([, p]) => p));
  for (const [p, {stop}] of heard) if (!now.has(p)) { stop(); heard.delete(p); if (unseen.delete(p)) tell(); }
  for (const p of now) if (!heard.has(p)) {
    const ended = () => p.runs.findLast((r) => r.ms !== null);
    const it = {last: ended() as unknown, stop: p.watch(() => {
      const run = ended();
      if (run && run !== it.last) { it.last = run; if (!seen(p)) { unseen.add(p); tell(); } }
    })};
    heard.set(p, it);
  }
}
watchPromptOwners(look);

export const ranUnseen = () => unseen.size > 0;
export function onRanUnseen(f: () => void) { told.add(f); }
/** The Prompts in sight have been looked at. */
export function lookedAtRuns() {
  let any = false;
  for (const p of unseen) if (seen(p)) { unseen.delete(p); any = true; }
  if (any) tell();
}
