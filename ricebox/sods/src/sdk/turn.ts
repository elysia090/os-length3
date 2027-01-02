const host = globalThis as {setImmediate?: (task: () => void) => unknown};

/** Real task turns for the host's other work: messages, timers, signals. */
export interface Turns {
  next(): Promise<void>;
  close(): void;
}

/** Node's check phase follows its timers and its poll phase, so both come
 * first. A chain of messages there keeps timers waiting for seconds, and the
 * first MessageEvent loads a fetch stack. */
export function turns(): Turns {
  let channel: MessageChannel | undefined;
  return {
    next: () => new Promise<void>(resolve => {
      if (host.setImmediate) { host.setImmediate(resolve); return; }
      channel ??= new MessageChannel();
      channel.port1.onmessage = () => resolve();
      channel.port2.postMessage(null);
    }),
    close() {
      channel?.port1.close();
      channel?.port2.close();
    },
  };
}
