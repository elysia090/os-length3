// Single-use physical output result; wait() is for a Worker, not a browser window.
export interface WriteTicket {
  readonly buffer: SharedArrayBuffer;
  reply(count: number): boolean;
  cancel(): boolean;
  wait(): number;
}
export function writeTicket(buffer?: SharedArrayBuffer): WriteTicket;
