// Prompt's bounded, unidirectional frame decoder. The only input to this
// decoder is the second physical serial line, never an application tty byte.
const magic = [0x50, 0x52, 0x4d, 0x31] as const; // PRM1
const hello = 1, ready = 2, exit = 3, fault = 4;
const nonceBytes = 16, frameBytes = 24;
type Result = {type: 'ready'} | {type: 'exit'; status: number};
type Phase = 'hello' | 'ready' | 'running' | 'closed';

export interface PromptGeometry {cols: number; rows: number}
export function validPromptGeometry({cols, rows}: PromptGeometry): boolean {
  return Number.isInteger(cols) && cols >= 1 && cols <= 240 &&
    Number.isInteger(rows) && rows >= 1 && rows <= 100;
}

function waitStatus(status: number) {
  const low = status & 127;
  return low === 0 ? (status & 255) === 0 : status <= 255 && low <= 64;
}

/** HELLO is a zero-session frame emitted only after guest COM2 is configured.
 * Only then can its private Boot Owner read the one-use nonce and geometry. */
export function promptControl(geometry: PromptGeometry, event: (result: Result) => void,
  nonce = crypto.getRandomValues(new Uint8Array(nonceBytes))) {
  if (!validPromptGeometry(geometry) || !(nonce instanceof Uint8Array) ||
      nonce.length !== nonceBytes || !nonce.some(Boolean))
    throw new TypeError('Explicit Prompt geometry and session required');
  const challenge = new Uint8Array(nonceBytes + 4);
  challenge.set(nonce);
  const dimensions = new DataView(challenge.buffer);
  dimensions.setUint16(nonceBytes, geometry.cols, true);
  dimensions.setUint16(nonceBytes + 2, geometry.rows, true);
  const frame = new Uint8Array(frameBytes);
  let phase: Phase = 'hello', used = 0, offered = 0, failed = false;
  const refuse = (reason: string): never => {
    phase = 'closed';
    failed = true;
    throw new Error(reason);
  };
  function read(accepted: boolean): number | undefined {
    if (phase !== 'ready' || offered >= challenge.length) {
      if (accepted) refuse('No offered Prompt control byte');
      return;
    }
    if (accepted) { ++offered; return; }
    return challenge[offered];
  }
  function write(bytes: Uint8Array) {
    for (const byte of bytes) {
      if (phase === 'closed') refuse('Prompt control stream is closed');
      frame[used++] = byte;
      if (used !== frameBytes) continue;
      used = 0;
      const type = frame[4], status = frame[6]! + (frame[7]! << 8);
      if (frame[5] !== 0 || !magic.every((expected, i) => expected === frame[i]))
        refuse('Malformed Prompt control frame');
      const identity = frame.subarray(8);
      if (phase === 'hello') {
        if (type !== hello || status !== 0 || identity.some(Boolean))
          refuse('Expected Prompt HELLO');
        phase = 'ready';
        continue;
      }
      if (offered !== challenge.length ||
          !identity.every((expected, i) => expected === challenge[i]))
        refuse('Wrong Prompt control session');
      if (type === fault && status !== 0) refuse('Guest Prompt operation failed (errno ' + status + ')');
      if (phase === 'ready') {
        if (type !== ready || status !== 0) refuse('Expected Prompt READY');
        phase = 'running';
        event({type: 'ready'});
      } else {
        if (type !== exit || !waitStatus(status)) refuse('Invalid Prompt wait status');
        phase = 'closed';
        event({type: 'exit', status});
      }
    }
  }
  return {
    read, write,
    finish() {
      if (phase !== 'closed' || failed || used !== 0) refuse('Incomplete Prompt control stream');
    },
  };
}
