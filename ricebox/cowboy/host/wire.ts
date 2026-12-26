// What a guest's network card is plugged into. The guest runs Linux's own TCP, so what leaves the machine is
// frames; this is the other end of the cable, and turns them back into what is meant: streams and datagrams, handed
// to whoever answers for the outside (outside.ts). The cable loses and reorders nothing and no one else is on it, so
// there is no congestion to control and no checksum to work out: the card is told that each frame was checked.
//
//   ARP        every address asked for is this end's
//   UDP        a datagram out, any number back
//   TCP        a stream each connection: bytes wait on either side only within the window that side was given
//   others     nobody is there (IPv6, ICMP echo, fragments)
import type {Device, DeviceRequest} from '../../sods/src/sdk/index.ts';

/** What lies past the machine's network. */
export interface Outside {
  /** A stream is asked for to `to`: `far` is its other end, to be opened or refused, now or later. */
  connect(far: Far, to: {ip: Uint8Array; port: number}): void;
  /** A datagram was sent to `to`: what comes back, each time something does, is given to `reply`. */
  datagram(to: {ip: Uint8Array; port: number}, bytes: Uint8Array, reply: (bytes: Uint8Array) => void): void;
}
/** The far end of a guest's stream, as whoever answers for the outside holds it. */
export interface Far {
  /** Called when the guest sent, sends no more or let go (`take` has more, `gone` or `closed`); and when there is room for `give`. */
  onwrote: (() => void) | null;
  onroom: (() => void) | null;
  /** The connection is made. */
  opened(): void;
  /** It is not made: no way there (101), no such host (113), else refused. */
  refused(errno: number): void;
  /** Bytes for the guest: how many there was room for. */
  give(bytes: Uint8Array): number;
  /** The far side sends no more, after what was given. */
  finish(): void;
  /** The far side is gone, both ways. */
  close(): void;
  /** The next bytes the guest sent; none if nothing waits. */
  take(): Uint8Array;
  /** The guest sends no more, once what it sent is taken. */
  readonly gone: boolean;
  /** The guest let go of the connection, or it ended both ways. */
  readonly closed: boolean;
}

/** The guest's card, and this end of the cable. */
const CARD = [2, 0, 0, 0, 0, 2], HERE = [2, 0, 0, 0, 0, 1];
const VIRTIO = 10, ETHERNET = 14, IP = 20, TCP = 20;
/** The driver may leave checksums and the cutting of long segments to this end, which needs neither; it is given a card address. */
const FEATURES = 1 << 0 | 1 << 1 | 1 << 5 | 1 << 11;
const SEGMENT = 1460, SCALE = 4, HELD = 512 << 10;
const FIN = 1, SYN = 2, RST = 4, PSH = 8, ACK = 16;
/** How long the guest may leave bytes unanswered before they are sent again. */
const AGAIN = 1000;

const bigEndian = (bytes: Uint8Array) => new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
/** How far sequence number `a` is past `b`: they wrap. */
const past = (a: number, b: number) => (a - b) | 0;

/** A network card for a machine (`devices`), with `outside` at the other end of its cable. Unplugged, every
 * connection is let go: to do once the machine is closed. */
export function networkCard(outside: Outside): Device & {unplug(): void} {
  const frames: Uint8Array[] = [], room: DeviceRequest[] = [];
  const flows = new Map<string, Flow>();
  let packets = 0;

  function deliver() {
    while (frames.length && room.length) {
      const request = room.shift()!, frame = frames.shift()!;
      // A buffer too small for a frame is no driver's of this card.
      if (frame.length <= request.room && !request.reply(frame)) frames.unshift(frame);
    }
  }
  /** A frame to the guest with `size` bytes after its Ethernet head. */
  function frame(type: number, size: number) {
    const bytes = new Uint8Array(VIRTIO + ETHERNET + size);
    bytes[0] = 2; // checked
    bytes.set(CARD, VIRTIO); bytes.set(HERE, VIRTIO + 6);
    bigEndian(bytes).setUint16(VIRTIO + 12, type);
    return bytes;
  }
  /** An IPv4 packet: fill what follows its head, then send it. */
  function packet(protocol: number, from: Uint8Array, to: Uint8Array, size: number) {
    const bytes = frame(0x0800, IP + size), head = bytes.subarray(VIRTIO + ETHERNET), view = bigEndian(head);
    view.setUint16(0, 0x4500); view.setUint16(2, IP + size); view.setUint16(4, packets++ & 0xffff); view.setUint16(6, 0x4000);
    head[8] = 64; head[9] = protocol;
    head.set(from, 12); head.set(to, 16);
    view.setUint16(10, sum(head.subarray(0, IP)));
    return {body: head.subarray(IP), send() { frames.push(bytes); deliver(); }};
  }

  class Flow implements Far {
    onwrote: Far['onwrote'] = null;
    onroom: Far['onroom'] = null;
    gone = false;
    closed = false;
    readonly #key: string;
    readonly #guest: Uint8Array;
    readonly #there: Uint8Array;
    readonly #ports: readonly [guest: number, there: number];
    readonly #first: Uint8Array;
    #open = false;
    /** The next byte expected of the guest, what it sent that is not taken, and the window it was last told. */
    #next: number;
    #sent: Uint8Array[] = [];
    #sentBytes = 0;
    #told = 0;
    /** For the guest: not sent yet; and sent but not answered, from sequence number `#from` to `#to`. */
    #waiting: Uint8Array[] = [];
    #waitingBytes = 0;
    #flight: {end: number; flags: number; bytes: Uint8Array}[] = [];
    #from = 1;
    #to = 1;
    #window: number;
    #scale = 0;
    #largest = 536;
    #ending = false;
    #ended = false;
    /** Most bytes of the guest's kept here, and how its window is scaled. */
    readonly #held: number;
    readonly #shift: number;
    #timer: ReturnType<typeof setTimeout> | undefined;

    constructor(key: string, ip: Uint8Array, tcp: Uint8Array) {
      const view = bigEndian(tcp);
      this.#key = key;
      this.#guest = ip.slice(12, 16); this.#there = ip.slice(16, 20);
      this.#ports = [view.getUint16(0), view.getUint16(2)];
      this.#first = ip.slice(0, IP + 8);
      this.#next = view.getUint32(4) + 1 >>> 0;
      this.#window = view.getUint16(14);
      const end = (tcp[12]! >> 4) * 4;
      let scaled = false;
      for (let at = TCP; at < end && tcp[at];) {
        if (tcp[at] === 1) { at++; continue; }
        if (tcp[at] === 2) this.#largest = Math.min(SEGMENT, view.getUint16(at + 2));
        if (tcp[at] === 3) { this.#scale = Math.min(14, tcp[at + 2]!); scaled = true; }
        at += Math.max(2, tcp[at + 1]!);
      }
      // Without scaling a window is what fits its field.
      this.#held = scaled ? HELD : 0xffff;
      this.#shift = scaled ? SCALE : 0;
    }
    #segment(flags: number, from: number, bytes: Uint8Array = new Uint8Array(0)) {
      const first = flags & SYN ? (this.#shift ? 8 : 4) : 0;
      const {body, send} = packet(6, this.#there, this.#guest, TCP + first + bytes.length), view = bigEndian(body);
      this.#told = Math.max(0, this.#held - this.#sentBytes) >> (flags & SYN ? 0 : this.#shift);
      view.setUint16(0, this.#ports[1]); view.setUint16(2, this.#ports[0]);
      view.setUint32(4, from); view.setUint32(8, this.#next);
      body[12] = (TCP + first) / 4 << 4; body[13] = flags;
      view.setUint16(14, this.#told = Math.min(0xffff, this.#told));
      if (first) { view.setUint32(TCP, 0x02040000 | SEGMENT); if (this.#shift) view.setUint32(TCP + 4, 0x01030300 | this.#shift); }
      body.set(bytes, TCP + first);
      send();
    }
    /** Send what the guest's window has room for; whether anything was. */
    #push(): boolean {
      let any = false;
      if (!this.#open) return any;
      while (this.#waiting.length) {
        const open = this.#window - past(this.#to, this.#from);
        if (open <= 0) break;
        const head = this.#waiting[0]!, bytes = head.subarray(0, Math.min(open, this.#largest));
        if (bytes.length < head.length) this.#waiting[0] = head.subarray(bytes.length); else this.#waiting.shift();
        this.#waitingBytes -= bytes.length;
        this.#fly(PSH | ACK, bytes, bytes.length);
        any = true;
      }
      if (this.#ending && !this.#ended && !this.#waiting.length) { this.#ended = any = true; this.#fly(FIN | ACK, new Uint8Array(0), 1); }
      return any;
    }
    #fly(flags: number, bytes: Uint8Array, length: number) {
      this.#segment(flags, this.#to, bytes);
      this.#to = this.#to + length >>> 0;
      this.#flight.push({end: this.#to, flags, bytes});
      this.#timer ??= setTimeout(this.#again, AGAIN);
    }
    readonly #again = () => {
      this.#timer = undefined;
      let from = this.#from;
      for (const {end, flags, bytes} of this.#flight) { this.#segment(flags, from, bytes); from = end; }
      if (this.#flight.length) this.#timer = setTimeout(this.#again, AGAIN);
    };
    #over() {
      this.closed = this.gone = true;
      clearTimeout(this.#timer);
      this.#waiting = []; this.#flight = []; this.#sent = [];
      this.#waitingBytes = this.#sentBytes = 0;
      if (flows.get(this.#key) === this) flows.delete(this.#key);
    }

    /** The guest has let go. */
    lost() { this.#over(); this.onwrote?.(); }
    /** A segment of the guest's, after the one that asked for this connection. */
    hear(tcp: Uint8Array) {
      const view = bigEndian(tcp), flags = tcp[13]!, from = view.getUint32(4), answered = view.getUint32(8);
      if (flags & RST) { this.lost(); return; }
      if (!this.#open) return; // it asks again: it is answered when the link is made
      if (flags & SYN) { this.#segment(SYN | ACK, 0); return; }
      if (flags & ACK && past(answered, this.#from) >= 0 && past(answered, this.#to) <= 0) {
        this.#window = view.getUint16(14) << this.#scale;
        if (past(answered, this.#from) > 0) {
          this.#from = answered;
          while (this.#flight.length && past(this.#flight[0]!.end, answered) <= 0) this.#flight.shift();
          const [head] = this.#flight;
          if (head?.bytes.length) head.bytes = head.bytes.subarray(head.bytes.length - past(head.end, answered));
          clearTimeout(this.#timer);
          this.#timer = this.#flight.length ? setTimeout(this.#again, AGAIN) : undefined;
        }
      }
      let bytes = tcp.subarray((tcp[12]! >> 4) * 4), end = !!(flags & FIN);
      const asks = bytes.length > 0 || end, known = past(this.#next, from);
      if (known < 0 || known > bytes.length) { bytes = new Uint8Array(0); end = false; }
      else bytes = bytes.subarray(known);
      if (bytes.length > this.#held - this.#sentBytes) { bytes = bytes.subarray(0, this.#held - this.#sentBytes); end = false; }
      if (bytes.length) { this.#sent.push(bytes.slice()); this.#sentBytes += bytes.length; this.#next = this.#next + bytes.length >>> 0; }
      if (end && !this.gone) { this.gone = true; this.#next = this.#next + 1 >>> 0; }
      const before = this.#to;
      if (bytes.length || end) this.onwrote?.();
      if (this.closed) return;
      this.#push();
      // What was sent since then said it too.
      if (asks && before === this.#to) this.#segment(ACK, this.#to);
      if (this.#ended && this.gone && !this.#flight.length && !this.#sent.length) { this.lost(); return; }
      if (this.#room() > 0) this.onroom?.();
    }
    /** A segment of a connection no one here has: it is told so. */
    unknown(tcp: Uint8Array) { this.#next = 0; this.#segment(RST, bigEndian(tcp).getUint32(8)); }
    #room() { return HELD - this.#waitingBytes - past(this.#to, this.#from); }

    opened() { if (this.closed || this.#open) return; this.#open = true; this.#segment(SYN | ACK, 0); }
    refused(errno: number) {
      if (this.closed || this.#open) return;
      if (errno === 113 || errno === 101) {
        const {body, send} = packet(1, this.#there, this.#guest, 8 + this.#first.length);
        body[0] = 3; body[1] = errno === 113 ? 1 : 0;
        body.set(this.#first, 8);
        bigEndian(body).setUint16(2, sum(body));
        send();
      } else this.#segment(RST | ACK, 0);
      this.#over();
    }
    give(bytes: Uint8Array) {
      if (this.closed || this.#ending) return bytes.length;
      const took = Math.max(0, Math.min(bytes.length, this.#room()));
      if (took) { this.#waiting.push(bytes.slice(0, took)); this.#waitingBytes += took; this.#push(); }
      return took;
    }
    finish() { if (this.closed) return; this.#ending = true; this.#push(); }
    close() { if (this.closed) return; this.#segment(RST | ACK, this.#to); this.#over(); }
    take() {
      const bytes = this.#sent.shift();
      if (!bytes) return new Uint8Array(0);
      this.#sentBytes -= bytes.length;
      // The guest waits for a window it was told is shut, and is told once it is well open.
      if (!this.gone && this.#told << this.#shift < SEGMENT * 2 && this.#held - this.#sentBytes >= this.#held / 2) this.#segment(ACK, this.#to);
      return bytes;
    }
  }

  function heard(bytes: Uint8Array) {
    if (bytes.length < ETHERNET + IP) return;
    const type = bigEndian(bytes).getUint16(12), body = bytes.subarray(ETHERNET);
    if (type === 0x0806) {
      // Who has this address? (An address that is asked about as the guest's own, to see whether it is free, is.)
      if (body[7] !== 1 || body.length < 28 || !body.subarray(14, 18).some(Boolean) || equal(body.subarray(14, 18), body.subarray(24, 28))) return;
      const answer = frame(0x0806, 28), out = answer.subarray(VIRTIO + ETHERNET);
      out.set(body.subarray(0, 8)); out[7] = 2;
      out.set(HERE, 8); out.set(body.subarray(24, 28), 14); out.set(body.subarray(8, 18), 18);
      frames.push(answer);
      deliver();
      return;
    }
    const view = bigEndian(body), head = (body[0]! & 15) * 4;
    if (type !== 0x0800 || body[0]! >> 4 !== 4 || view.getUint16(6) & 0x3fff) return;
    const data = body.subarray(head, Math.max(head, view.getUint16(2))), guest = body.slice(12, 16), ip = body.slice(16, 20);
    if (body[9] === 17 && data.length >= 8) {
      const ports = bigEndian(data.slice(0, 4)), port = ports.getUint16(2);
      outside.datagram({ip, port}, data.slice(8), bytes => {
        const {body: out, send} = packet(17, ip, guest, 8 + bytes.length), to = bigEndian(out);
        to.setUint16(0, port); to.setUint16(2, ports.getUint16(0)); to.setUint16(4, 8 + bytes.length);
        out.set(bytes, 8);
        send();
      });
    } else if (body[9] === 6 && data.length >= TCP) {
      const key = `${guest}:${bigEndian(data).getUint32(0)}:${ip}`, flags = data[13]!;
      let flow = flows.get(key);
      if (flow) { flow.hear(data); return; }
      if (flags & RST) return;
      flow = new Flow(key, body, data);
      if ((flags & (SYN | ACK)) !== SYN) { flow.unknown(data); return; }
      flows.set(key, flow);
      outside.connect(flow, {ip, port: bigEndian(data).getUint16(2)});
    }
  }

  const config = new Uint8Array(8);
  config.set(CARD);
  return {kind: 'network', features: FEATURES, queues: [256, 256], config,
    attached() { room.length = 0; },
    request(request) {
      if (request.queue === 0) { room.push(request); deliver(); return; }
      if (request.queue === 1) heard(request.bytes.subarray(VIRTIO));
      request.reply();
    },
    unplug() { frames.length = 0; for (const flow of [...flows.values()]) flow.lost(); }};
}

const equal = (a: Uint8Array, b: Uint8Array) => a.every((byte, i) => byte === b[i]);
/** The internet checksum. */
function sum(bytes: Uint8Array): number {
  let total = 0;
  for (let i = 0; i < bytes.length; i++) total += i & 1 ? bytes[i]! : bytes[i]! << 8;
  while (total > 0xffff) total = (total & 0xffff) + (total >>> 16);
  return ~total & 0xffff;
}
