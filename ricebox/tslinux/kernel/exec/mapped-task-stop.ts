// One task owns one resident CPU and the exact stop left by its last turn.
import type {MappedCodeReady, MappedContext, MappedCpu, MappedSpace, MappedStop, MappedSyscall} from '../../../sods/userspace.mjs';

type Code = Extract<MappedStop, {kind: 'need-code'}>;
type Slice = Extract<MappedStop, {kind: 'timeslice'}>;
type Exit = Extract<MappedStop, {kind: 'exit'}>;
type Parked = MappedStop | MappedCodeReady;
type Phase = 'new' | 'advancing' | 'parked' | 'retiring' | 'retired' | 'failed';

export class MappedTaskStops {
  readonly #cpu: MappedCpu;
  readonly #space: MappedSpace;
  readonly #initial: Parameters<MappedCpu>[1] & {budget:number};
  readonly #checkOwner: () => void;
  readonly #signal?: AbortSignal;
  #phase: Phase = 'new';
  #stop?: Parked;
  #retirementError: unknown;

  constructor(cpu: MappedCpu, space: MappedSpace, initial: Parameters<MappedCpu>[1],
      checkOwner: () => void, signal?: AbortSignal) {
    const budget = initial.budget ?? 8192;
    if (!Number.isSafeInteger(budget) || budget <= 0 || budget > 0xffffffff)
      throw new RangeError('mapped task budget must be a positive u32');
    this.#cpu = cpu; this.#initial = {...initial, budget};
    this.#checkOwner = checkOwner; this.#signal = signal;
    if (!signal) { this.#space = space; return; }
    // Revocation is visible synchronously, even while a code reply is parked.
    // Do not close the underlying VM here: cleanup waits for that turn to end.
    const revoked = Object.freeze({});
    this.#space = Object.freeze({
      memory: space.memory,
      get generation() {
        if(signal.aborted)return revoked;
        const generation=space.generation; return signal.aborted?revoked:generation;
      },
      find: (pc: bigint, generation: object) => signal.aborted ? undefined : space.find(pc, generation),
      permits: (at: bigint, n: bigint, access: 'read' | 'write') =>
        !signal.aborted && space.permits(at, n, access) && !signal.aborted,
      beginRead: (at: bigint, n: bigint) => !signal.aborted && space.beginRead(at, n) && !signal.aborted,
      beginWrite: (at: bigint, n: bigint) => !signal.aborted && space.beginWrite(at, n) && !signal.aborted,
    });
  }

  #check(): void {
    this.#signal?.throwIfAborted();
    this.#checkOwner();
    this.#signal?.throwIfAborted();
  }

  #park<T extends Parked>(stop: T): T {
    // Keep the exact stop even when an owner check fails before publication.
    this.#stop = stop;
    this.#check();
    this.#phase = 'parked';
    return stop;
  }

  #fail(error: unknown): never {
    this.#phase = 'parked';
    this.#signal?.throwIfAborted();
    throw error;
  }

  #claim(stop: Parked): void {
    if (this.#phase !== 'parked' || this.#stop !== stop) throw new Error('Mapped task does not own this parked stop');
    this.#phase = 'advancing';
  }

  #advance<T extends MappedStop>(stop: Parked, advance: () => T): T {
    this.#claim(stop);
    try { this.#check(); return this.#park(advance()); } catch (error) { return this.#fail(error); }
  }

  start(): MappedStop {
    if (this.#phase !== 'new') throw new Error('Mapped task already started');
    this.#phase = 'advancing';
    try { this.#check(); return this.#park(this.#cpu(this.#space, this.#initial)); }
    catch (error) { return this.#fail(error); }
  }

  async supply(stop: Code): Promise<MappedCodeReady> {
    this.#claim(stop);
    try { this.#check(); return this.#park(await stop.prepare()); } catch (error) { return this.#fail(error); }
  }

  nextCode(stop: MappedCodeReady, grant=this.#initial.budget): MappedStop {
    return this.#advance(stop, () => stop.run(grant, () => this.#check()));
  }
  next(stop: Slice): MappedStop { return this.#advance(stop, () => stop.resume()); }
  reply(stop: MappedSyscall, result: bigint, fsBase?: bigint): MappedStop {
    return this.#advance(stop, () => stop.resume(result, {fsBase}));
  }
  redirect(stop: Slice | MappedSyscall, context: MappedContext): MappedStop {
    return this.#advance(stop, () => stop.enter(context));
  }
  exit(stop: MappedSyscall, status: number): Exit { return this.#advance(stop, () => stop.exit(status)); }

  /** Discard produces no guest wait status. Only a completed turn may retire. */
  retire(stop?: Slice | MappedSyscall | MappedCodeReady): void {
    if (stop !== undefined && (this.#phase !== 'parked' || this.#stop !== stop))
      throw new Error('Mapped task does not own this parked stop');
    if (this.#phase === 'retired') return;
    if (this.#phase === 'failed') throw this.#retirementError;
    if (this.#phase === 'advancing' || this.#phase === 'retiring') throw new Error('Mapped task turn has not ended');
    this.#phase = 'retiring';
    try {
      if (this.#stop && this.#stop.kind !== 'exit') this.#stop.discard();
      this.#stop = undefined; this.#phase = 'retired';
    } catch (cause) {
      this.#phase = 'failed'; this.#retirementError = cause; throw cause;
    }
  }
}
