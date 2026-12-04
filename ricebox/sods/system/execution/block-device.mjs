// C owns virtqueue, DMA, IRQs and status. This lends a bounded physical
// byte extent and completes the specific C ticket after its host operation.
const u64 = x => typeof x === 'bigint' && x >= 0n && x < (1n << 64n);

export const blockAddress = 0x38000000n;

export class BlockDevice {
  address = blockAddress;
  constructor({identity, generation, volume}) {
    if (!Array.isArray(identity) || identity.length !== 4 ||
        !identity.every(u64) || !identity.slice(0, 2).some(Boolean) ||
        !identity.slice(2).some(Boolean) || !u64(generation) || !generation)
      throw new TypeError('explicit block authority and generation required');
    if (!Number.isSafeInteger(volume?.bytes) || volume.bytes < 512 || volume.bytes % 512 ||
        !['read', 'write', 'flush', 'close'].every(name => typeof volume[name] === 'function'))
      throw new TypeError('one bounded physical block volume required');
    this.identity = identity.slice();
    this.generation = generation;
    this.volume = volume;
    this.bytes = volume.bytes;
  }

  attach({vm, memory, scratch, generation}) {
    if (this.vm || this.closed || generation !== this.generation) throw new Error('unique block lease');
    this.vm = vm;
    this.memory = memory;
    this.ticket = scratch + 128;
    this.reply = scratch + 4096;
    const grant = new DataView(memory.buffer, scratch, 96);
    for (let i = 0; i < 4; ++i) grant.setBigUint64(i * 8, this.identity[i], true);
    grant.setBigUint64(32, 1n, true); // Block resource, not a path or network grant.
    grant.setBigUint64(40, generation, true);
    grant.setBigUint64(48, 1n, true);
    grant.setBigUint64(56, 0n, true);
    grant.setBigUint64(64, 0n, true);
    grant.setBigUint64(72, BigInt(this.bytes), true);
    grant.setUint32(80, 4096, true);
    grant.setUint32(84, 3, true);
    grant.setUint32(88, 1, true);
    grant.setUint32(92, 0, true);
    if (vm.vm_block_grant(scratch) !== 0) throw new Error('C refused block grant');
  }

  async handle(result) {
    if (result !== 50n || this.closed || !this.vm || this.busy)
      throw new Error('one pending C block ticket required');
    const vm = this.vm, bytes = new Uint8Array(this.memory.buffer);
    const op = vm.vm_block_request(this.ticket) - 1;
    const offset = Number(vm.vm_block_offset()), count = vm.vm_block_extent();
    const ticket = bytes.slice(this.ticket, this.ticket + 72);
    if (op !== 0 && op !== 1 && op !== 4) throw new Error('unexpected C block operation');
    if (op === 4 ? count !== 0 :
        !Number.isSafeInteger(offset) || offset < 0 || offset % 512 ||
        !Number.isInteger(count) || count < 512 || count > 4096 || count % 512 ||
        offset > this.bytes - count) throw new Error('unexpected C block extent');
    let input;
    if (op === 1) {
      const at = vm.vm_block_payload();
      if (!Number.isSafeInteger(at) || at < 1 || at > bytes.length - count)
        throw new Error('unexpected C payload extent');
      input = bytes.slice(at, at + count);
    }
    this.busy = true;
    try {
      let reply, error = 0;
      try {
        if (op === 0) {
          reply = await this.volume.read(offset, count);
          if (!(reply instanceof Uint8Array) || reply.length !== count)
            throw new Error('short volume read');
        } else if (op === 1) await this.volume.write(offset, input);
        else await this.volume.flush();
      } catch {
        // Failed storage is a Linux block I/O error, never a zero read or a
        // durable success receipt. C publishes the virtqueue error once.
        reply = undefined;
        error = 1;
      }
      const current = new Uint8Array(this.memory.buffer);
      current.set(ticket, this.ticket);
      if (reply) current.set(reply, this.reply);
      if (vm.vm_block_reply(this.ticket, this.reply, reply?.length ?? 0, error) !== 0)
        throw new Error('C refused block completion');
    } finally { this.busy = false; }
  }

  close() {
    if (this.busy) throw new Error('cannot close a pending C block ticket');
    return this.closed ??= Promise.resolve().then(() => this.volume.close());
  }
}
