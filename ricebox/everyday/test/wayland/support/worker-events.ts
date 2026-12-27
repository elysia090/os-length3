// What a guest Worker says (distribution/runtime/guest/guest.worker.ts), as these fixtures read it.
export type GuestEvent =
  | {type: 'output'; fd: number; bytes: Uint8Array; epoch: number}
  | {type: 'output-boundary'; sentBytes: number}
  | {type: 'tty'; lflag: number}
  | {type: 'waiting'; for: 'input' | 'time' | 'other'; ms: number}
  | {type: 'changes'; files: {path: string; bytes: Uint8Array}[]}
  | {type: 'exit'; status: number}
  | {type: 'error'; message: string};
