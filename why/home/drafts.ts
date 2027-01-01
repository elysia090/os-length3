// What is half written stays with what it was written for: a conversation's reply by its address, a board's post by the
// board. It is there again when one comes back to it, after the page is read again too; gone only when it is sent.

const MOST = 50;

export class Drafts {
  readonly #kept: Map<string, string>;
  readonly #name: string;
  /** Kept in this browser under `name` (whose they are is in it: another account's are never shown). */
  constructor(name: string) {
    this.#name = `why.drafts.${name}`;
    let was: unknown = null;
    try { was = JSON.parse(localStorage.getItem(this.#name) ?? 'null'); } catch { /* none kept */ }
    this.#kept = new Map(Array.isArray(was) ? was.filter((x): x is [string, string] => Array.isArray(x) && typeof x[0] === 'string' && typeof x[1] === 'string') : []);
  }
  #keep() {
    try { if (this.#kept.size) localStorage.setItem(this.#name, JSON.stringify([...this.#kept].slice(-MOST))); else localStorage.removeItem(this.#name); } catch { /* kept while the page is open */ }
  }
  /** What is half written for `key`, or nothing. */
  get(key: string): string { return this.#kept.get(key) ?? ''; }
  /** Written for `key` as it is now; nothing written, nothing kept. */
  set(key: string, text: string) { this.#kept.delete(key); if (text) this.#kept.set(key, text); this.#keep(); }
  /** Sent: it goes. */
  sent(key: string) { this.#kept.delete(key); this.#keep(); }
}
