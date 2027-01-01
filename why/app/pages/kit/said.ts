import {h} from '../../ui/dom.ts';
import {store, walkRepo} from '../../../repo/repos.ts';
import type {Context} from './context.ts';

// What someone said, as they wrote it: an address on the web leads there, and the name of a file of one's own opens it.

const TOKEN = /https?:\/\/[^\s<>"]+[^\s<>".,:;!?)\]}'’]|[\p{L}\p{N}_-][\p{L}\p{N}._/-]*\.[A-Za-z][A-Za-z0-9]{0,5}(?![\p{L}\p{N}])/gu;

/** Each file of one's repos by its path and by its name alone (the first repo with one has it), read once a minute at most. */
let known: {at: number; files: Promise<Map<string, {repo: string; path: string}>>} | null = null;
function files(repo: string | null) {
  if (known && Date.now() - known.at < 60_000) return known.files;
  const read = async () => {
    const found = new Map<string, {repo: string; path: string}>();
    const names = await store.names();
    // The repo in hand is the one most likely spoken of.
    for (const name of repo && names.includes(repo) ? [repo, ...names.filter((x) => x !== repo)] : names) {
      for (const {path, entry} of await walkRepo(name, {shown: true})) {
        if (entry.kind !== 'file') continue;
        for (const key of [path, path.split('/').at(-1)!]) if (!found.has(key)) found.set(key, {repo: name, path});
      }
    }
    return found;
  };
  const mine = {at: Date.now(), files: read().catch(() => new Map<string, {repo: string; path: string}>())};
  known = mine;
  return mine.files;
}

/** `text` as nodes; a file's name becomes the way to it once it is known to be one's own. */
export function said(ctx: Context, text: string): Node[] {
  const out: Node[] = [];
  let from = 0;
  for (const m of text.matchAll(TOKEN)) {
    const word = m[0];
    out.push(document.createTextNode(text.slice(from, m.index)));
    from = m.index + word.length;
    if (/^https?:/.test(word)) { out.push(h('a', {class: 'leads', href: word, target: '_blank', rel: 'noopener noreferrer'}, word)); continue; }
    const plain = document.createTextNode(word);
    out.push(plain);
    void files(ctx.repo).then((all) => {
      const at = all.get(word);
      if (!at || !plain.parentNode) return;
      const go = h('button', {type: 'button', class: 'leads'}, word);
      go.addEventListener('click', (e) => { e.stopPropagation(); ctx.openRepo(at.repo, at.path); });
      plain.replaceWith(go);
    });
  }
  out.push(document.createTextNode(text.slice(from)));
  return out;
}
