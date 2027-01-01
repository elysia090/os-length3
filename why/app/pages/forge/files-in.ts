import {store} from '../../../repo/repos.ts';

// Files dragged in from the desktop go into the repo in hand: into the folder of the index they are let go over, else
// beside the file on the paper; a name already there is never written over (the new one is "name (2)").

/** `name`, or the first of "name (2)", "name (3)"… that `taken` does not have (before its extension, if it has one). */
function freeName(name: string, taken: Set<string>): string {
  const dot = name.lastIndexOf('.') > 0 ? name.lastIndexOf('.') : name.length;
  let free = name;
  for (let n = 2; taken.has(free); n++) free = `${name.slice(0, dot)} (${n})${name.slice(dot)}`;
  return free;
}

/** `files` put in `repo`'s folder `dir`, none written over: the path of the first put in, or null for none. */
async function putIn(repo: string, dir: string, files: File[]): Promise<string | null> {
  const taken = new Set((await store.tree(repo, dir).catch(() => [])).map((e) => e.name));
  let first: string | null = null;
  for (const f of files) {
    const name = freeName(f.name, taken);
    taken.add(name);
    const path = dir ? `${dir}/${name}` : name;
    // A folder dragged in reads as no bytes at all: it is left where it was.
    const bytes = await f.arrayBuffer().then((b) => new Uint8Array(b), () => null);
    if (!bytes) continue;
    await store.put(repo, path, bytes);
    first ??= path;
  }
  return first;
}

/** `frame` takes files from the desktop; let go, the first is opened. What would take them is outlined meanwhile. */
export function takeFiles(frame: HTMLElement, paper: HTMLElement, o: {repo(): string | null; folder(): string; open(path: string): void}) {
  let on: HTMLElement | null = null;
  const over = (el: HTMLElement | null) => { if (el === on) return; on?.classList.remove('taking'); (on = el)?.classList.add('taking'); };
  const target = (e: DragEvent) => (e.target as Element).closest<HTMLElement>('.index-line[data-folder]') ?? paper;
  frame.addEventListener('dragover', (e) => {
    if (!o.repo() || !e.dataTransfer?.types.includes('Files')) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
    over(target(e));
  });
  frame.addEventListener('dragleave', (e) => { if (!frame.contains(e.relatedTarget as Node | null)) over(null); });
  frame.addEventListener('drop', (e) => {
    const repo = o.repo(), files = [...e.dataTransfer?.files ?? []], to = target(e);
    over(null);
    if (!repo || !files.length) return;
    e.preventDefault();
    void putIn(repo, to === paper ? o.folder() : to.dataset.path!, files).then((first) => { if (first && o.repo() === repo) o.open(first); });
  });
}
