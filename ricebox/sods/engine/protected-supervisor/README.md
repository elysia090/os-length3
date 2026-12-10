# Protected CPU supervisor

This separate offline package runs the supported straight-line subset of
Sods' flat 32-bit protected CPU with one periodic notification source. It
does not inject a guest interrupt, implement a device or boot Linux. It does
not use wall time, network, or callbacks into the host.

Build with GNU make, the locked Rust toolchain and Node:

    make protected-supervisor-package

Install the emitted local tarball, without fetching dependencies:

    npm install --offline --ignore-scripts ./build/sods-protected-supervisor-0.0.1.tgz

From an application using Node:

    import {readFile} from 'node:fs/promises';
    import {openProtectedSupervisor} from 'sods-protected-supervisor';

    const wasm = await readFile(new URL(import.meta.resolve('sods-protected-supervisor/cpu.wasm')));
    const create = await openProtectedSupervisor(wasm);
    const ram = Uint8Array.of(0xfb, 0x90, 0x90, 0xf4); // STI; NOP; NOP; HLT
    const guest = create({
      frames: 1, physicalBits: 39, ram, entry: 0n,
      timer: {now: 0n, first: 1n, period: 4n},
    });
    const first = guest.run(4);   // notification at IP 2 after two retirements
    const id = guest.takeNotification(); // 1n, returned only once
    const rest = guest.run(4);    // precise-fence at the unexecuted HLT

The module must be the matching opt-in CPU artifact. The ordinary protected
CPU and userspace Wasm are different capabilities, not fallbacks. Each
instance seeds its own RAM. Times and IDs are unsigned 64-bit bigints, with
one unit of virtual time per completed instruction. The positive period and
first deadline are supplied as plain own data options.

- Synchronous `run(maxUnits)` performs up to the requested positive work
  (at most one million issued instructions). A notification can stop it
  sooner. Issued and retired work are separate.
- `poll()` observes the currently reached boundary without issuing a unit;
  it can offer a ready notification. `snapshot()` reads without offering
  anything. `next: null` means no later scheduled deadline.
- A notification is held until `takeNotification()` returns its identity.
  Until then `run`/`poll` report `awaiting-supervisor`; afterwards `run`
  resumes from the same boundary. Taking a notification does not deliver an
  interrupt to the CPU. Nothing calls back into the host during a grant.
- While masked, elapsed edges coalesce into one latch. The open boundary
  after a successful successor to STI may offer it. No expiration log, device
  ACK, asynchronous arrival or HLT wake-up is modeled.
- A `precise-fence` leaves the next unsupported action untouched and reports
  its IP. This session does not execute past it. `cancelTimer()` succeeds only
  when no due or unread notification would be dropped. It does not turn the
  CPU into a board or switch execution modes.

Normal Sods and the ordinary protected CPU loader are unchanged. Callers
must choose this package and its CPU explicitly. When the machine adapter is
managed outside the build directory, set
`MACHINE_ADAPTER=/path/to/src/machine/cpu/index.mjs` to its matching version.
