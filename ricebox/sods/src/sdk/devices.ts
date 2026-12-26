/** What a machine's virtio devices are answered by. The engine owns the bus
 * and the queues; a device here sees one request at a time and may answer
 * it at once or later. */
import type {EngineExports} from './abi.ts';
import type {Bytes} from './contracts.ts';
import {transfer} from './bytes.ts';

/** A request: its bytes, which are the device's to keep, and room for an answer. */
export interface DeviceRequest {
  queue: number;
  bytes: Bytes;
  room: number;
  /** Answer once. `false`: the driver withdrew the request. */
  reply(bytes?: Uint8Array): boolean;
}
export interface Device {
  kind: 'network' | 'disk' | 'console' | 'files';
  features?: number;
  /** Entries of each queue: powers of two. */
  queues: readonly number[];
  config: Uint8Array;
  /** Called before the first request, and again for a resumed machine. */
  attached?(line: DeviceLine): void;
  request(request: DeviceRequest): void;
}
export interface DeviceLine {
  /** Change configuration bytes and tell the driver. */
  configure(at: number, bytes: Uint8Array): void;
}

const KIND = {network: 1, disk: 2, console: 3, files: 9} as const;

/** Connect the devices to an engine. The function it returns serves all requests announced so far. */
export function attachDevices(e: EngineExports, devices: readonly Device[], resumed: boolean, wake: () => void): () => boolean {
  if (!devices.length) return () => false;
  if (!e.sods_device_attach || !e.sods_device_next || !e.sods_device_reply || !e.sods_device_config || !e.sods_device_restart)
    throw new TypeError('device ABI unavailable');
  if (!resumed) for (const device of devices) {
    const head = new Uint32Array([KIND[device.kind], device.features ?? 0, device.queues.length, ...device.queues]);
    const description = new Uint8Array(head.byteLength + device.config.length);
    description.set(new Uint8Array(head.buffer));
    description.set(device.config, head.byteLength);
    transfer(e, description);
    if (e.sods_device_attach() !== 1) throw new RangeError('invalid device');
  }
  devices.forEach((device, index) => device.attached?.({
    configure(at, bytes) {
      transfer(e, bytes);
      if (e.sods_device_config!(index, at) !== 1) throw new RangeError('device configuration');
      wake();
    },
  }));
  if (resumed) e.sods_device_restart();
  return () => {
    let served = false;
    for (;;) {
      const at = e.sods_device_next!() >>> 0;
      if (!at) return served;
      served = true;
      const [index, queue, token, length, room] = new Uint32Array(e.memory.buffer.slice(at, at + 20));
      const bytes = new Uint8Array(e.memory.buffer).slice(at + 20, at + 20 + length!);
      let answered = false;
      devices[index!]!.request({queue: queue!, bytes, room: room!, reply(answer = new Uint8Array()) {
        if (answered) throw new Error('a request is answered once');
        if (answer.length > room!) throw new RangeError('an answer larger than its room');
        answered = true;
        transfer(e, answer);
        const taken = e.sods_device_reply!(index!, queue!, token!) === 1;
        wake();
        return taken;
      }});
    }
  };
}

/** A disk of 512-byte sectors. Requests are served in their order, so a
 * flush covers every write before it. */
export interface DiskStore {
  readonly bytes: number;
  read(at: number, bytes: Uint8Array): void | Promise<void>;
  write(at: number, bytes: Uint8Array): void | Promise<void>;
  flush(): void | Promise<void>;
}
export function virtioDisk(store: DiskStore): Device {
  if (!Number.isSafeInteger(store.bytes) || store.bytes <= 0 || store.bytes % 512) throw new RangeError('disk size');
  const config = new Uint8Array(24);
  new DataView(config.buffer).setBigUint64(0, BigInt(store.bytes / 512), true);
  const FLUSH = 1 << 9;
  const inside = (at: number, length: number) => length % 512 === 0 && at + length <= store.bytes;
  let order: Promise<void> | undefined;
  function serve({bytes, room, reply}: DeviceRequest): void | Promise<void> {
    const answer = new Uint8Array(room), status = (code: number) => { answer[room - 1] = code; reply(answer); };
    const failed = () => status(1);
    if (bytes.length < 16) return void status(1);
    const view = new DataView(bytes.buffer), type = view.getUint32(0, true);
    const at = Number(view.getBigUint64(8, true)) * 512;
    let work: void | Promise<void> = undefined;
    try {
      if (type === 0 && inside(at, room - 1)) work = store.read(at, answer.subarray(0, room - 1));
      else if (type === 1 && inside(at, bytes.length - 16)) work = store.write(at, bytes.subarray(16));
      else if (type === 4) work = store.flush();
      else if (type === 8) { answer.set(new TextEncoder().encode('sods')); }
      else return void status(type === 0 || type === 1 ? 1 : 2);
    } catch { return void failed(); }
    if (work instanceof Promise) return work.then(() => status(0), failed);
    status(0);
  }
  return {kind: 'disk', features: FLUSH, queues: [128], config, request(request) {
    if (order) { order = order.then(() => serve(request)); return; }
    const work = serve(request);
    if (work) { const mine: Promise<void> = order = work.then(() => { if (order === mine) order = undefined; }); }
  }};
}

/** A byte channel with the guest, /dev/virtio-ports/NAME there. */
export interface Channel {
  name: string;
  /** Bytes from the guest. A promise tells the guest to wait before it sends more. */
  receive(bytes: Bytes): void | Promise<void>;
  attached?(send: (bytes: Uint8Array) => void): void;
}
/** Named byte channels. They carry anything at once in both directions and
 * drop nothing: what the guest has not made room for waits here. */
export function virtioChannels(channels: readonly Channel[]): Device {
  const MULTIPORT = 2, config = new Uint8Array(12);
  new DataView(config.buffer).setUint32(4, channels.length + 1, true);
  // Port 0 has the first pair of queues, the control messages the second.
  const waiting: Uint8Array[][] = Array.from({length: channels.length + 2}, () => []);
  const free: DeviceRequest[][] = waiting.map(() => []);
  function flow(pair: number) {
    const bytes = waiting[pair]!, room = free[pair]!;
    while (bytes.length && room.length) {
      const request = room.shift()!, first = bytes[0]!;
      if (first.length <= request.room) bytes.shift();
      else bytes[0] = first.subarray(request.room);
      request.reply(first.subarray(0, request.room));
    }
  }
  const send = (pair: number, bytes: Uint8Array) => { if (bytes.length) { waiting[pair]!.push(bytes.slice()); flow(pair); } };
  function control(port: number, event: number, value: number, rest = new Uint8Array()) {
    const message = new Uint8Array(8 + rest.length), view = new DataView(message.buffer);
    view.setUint32(0, port, true); view.setUint16(4, event, true); view.setUint16(6, value, true);
    message.set(rest, 8);
    send(1, message);
  }
  return {kind: 'console', features: MULTIPORT, queues: waiting.flatMap((_, i) => i === 1 ? [64, 64] : [64, 64]), config,
    attached() {
      for (const list of free) list.length = 0;
      channels.forEach((channel, i) => channel.attached?.(bytes => send(i + 2, bytes)));
    },
    request(request) {
      const pair = request.queue >> 1;
      if (!(request.queue & 1)) { free[pair]!.push(request); flow(pair); return; }
      const {bytes} = request;
      if (pair === 1 && bytes.length >= 8) {
        const view = new DataView(bytes.buffer), port = view.getUint32(0, true), event = view.getUint16(4, true);
        const READY = 0, ADD = 1, PORT_READY = 3, OPEN = 6, NAME = 7;
        if (event === READY && view.getUint16(6, true)) channels.forEach((_, i) => control(i + 1, ADD, 1));
        else if (event === PORT_READY && channels[port - 1]) {
          control(port, NAME, 1, new TextEncoder().encode(channels[port - 1]!.name));
          control(port, OPEN, 1);
        }
      } else if (pair > 1) {
        const taken = channels[pair - 2]!.receive(bytes);
        if (taken) { void taken.then(() => request.reply()); return; }
      }
      request.reply();
    }};
}
