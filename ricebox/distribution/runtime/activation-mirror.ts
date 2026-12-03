// Existing outside changes must not disappear while the admitted guest is
// awaiting authenticated image bodies. This FIFO belongs to one activation,
// not the page, repository, next owner, or a stored replay receipt.
export interface MirrorPut {
  type: 'put';
  path: string;
  what: Uint8Array | null | 'dir';
}
export class ActivationMirror {
  #work: Pick<MirrorPut, 'path' | 'what'>[] | null = [];
  #draining = false;
  #bytes = 0;
  readonly #limit: number;
  readonly #capacity: number;
  constructor(limit = 2000, capacity = 32 << 20) { this.#limit = limit; this.#capacity = capacity; }
  offer(put: MirrorPut): void {
    const q = this.#work;
    if (!q) throw new Error('Guest startup mirror is closed');
    const value = put.what, size = value instanceof Uint8Array ? value.byteLength : 0;
    const bytes = put.path.length * 2 + size;
    if (q.length >= this.#limit || bytes > this.#capacity - this.#bytes) {
      this.close();
      throw new Error('Too many repository updates during guest startup; reopen the Prompt');
    }
    // A Worker message's ordinary fixed whole buffer is already private.
    // Keep only the two fields we consume. A borrowed view or shared/growable
    // backing must not pin uncharged bytes or be changed after admission.
    const what = value instanceof Uint8Array && (!(value.buffer instanceof ArrayBuffer) ||
      value.buffer.resizable || size !== value.buffer.byteLength)
      ? Uint8Array.from(new Uint8Array(value.buffer, value.byteOffset, size)) : value;
    q.push({path: put.path, what});
    this.#bytes += bytes;
  }
  *drain(check: () => void): IterableIterator<Pick<MirrorPut, 'path' | 'what'>> {
    const q = this.#work;
    if (!q) throw new Error('Guest startup mirror is closed');
    if (this.#draining) throw new Error('Guest startup mirror already has a reader');
    this.#draining = true;
    try {
      for (let i = 0; i < q.length; i++) {
        check();
        if (this.#work !== q) throw new Error('Guest startup mirror was retired');
        yield q[i]!;
      }
      check();
      if (this.#work !== q) throw new Error('Guest startup mirror was retired');
    } finally { this.close(); }
  }
  close(): void { this.#work = null; this.#bytes = 0; }
}
