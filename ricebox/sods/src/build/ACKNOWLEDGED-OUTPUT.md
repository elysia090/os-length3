# Optional acknowledged stdout: a live local inbox

`make package-acknowledged` builds an explicitly selected offline `sods`
package, retaining `sods/compiler.wasm`, `open`, `run`, `sods/userspace`, and
`sods/write-ticket`. The ordinary `make package` does not include this profile.
Use the ordinary synchronous `runImage(image, write)` when the real destination
cannot commit and later return its receipt (including an ordinary PTY).
Neither a write callback nor a write-ticket settlement makes it an inbox.

This profile admits one owned process with plain positive `write(1, p, n)`
requests of at most 4096 readable bytes. It does not implement writev,
sendfile, stderr, port/REP I/O, input acknowledgements, a mapped CPU, or
arbitrary sinks. Choose the profile before executing the guest.

## The installed API

```js
import {createImageCompiler} from 'sods';
import {createOutputInbox, startAcknowledgedOutput} from 'sods/acknowledged-output';

// Supply the bytes of installed `sods/compiler-acknowledged.wasm`, not the
// normal compiler. Keep the same ELF and ordinary Image creation.
const image = (await createImageCompiler(acknowledgedCompilerBytes))(elfBytes);
const inbox = createOutputInbox();
const session = await startAcknowledgedOutput(image, inbox.connect());

let exit, waiting;
for (;;) {
  const event = session.step();
  if (event.kind === 'budget') continue;
  if (event.kind === 'need-code') { await event.resume(); continue; }
  if (event.kind === 'exit') { exit = event.status; break; }
  const job = session.issue(event.handle);        // Rust marks possibly issued
  const reply = await job.submit();               // This same receiver commits
  if (reply.kind !== 'committed' && reply.kind !== 'already-committed') {
    waiting = {event, job, reason:reply.kind};   // Keep session and inbox live
    break;
  }
  if (!reply.acknowledge() || !session.publish(event.handle))
    throw new Error('receipt did not settle this live owner');
}
const output = inbox.read();                     // Only committed prefixes
if (exit !== undefined) {
  session.close();
  inbox.close();
}
// When waiting is set, retain session/inbox/waiting for same-live-peer query.
// A transport exception is the same unresolved case, not a fallback.
```

A `write` event before `issue` may be canceled by its exact `event.handle`,
with neither CPU advancement nor wire sequence spent. After `issue`, pause
instead of abandoning the owner. While paused you may call `job.query()` on
that same live receiver. A reply may be `not-recorded` (no effect, still
unresolved) or `already-committed` (the old genuine receipt). `job.submit()`
retries that *exact* outstanding offer on the same live connection. `acknowledge`
records the receipt but leaves the guest paused. `publish` commits the Linux
short-write result and retires that syscall once. The next guest write obtains
its source bytes afresh. A terminal count of zero completes this syscall with
zero, not a guarantee of further guest progress.

The stable capability is the endpoint from this real inbox, not numeric
labels. The page/parent can own the inbox and transfer its `endpoint.port`
once to a real worker before starting the guest. Keep the connected guest and
inbox live across pause/resume. Neither the handle nor its state is transferable
for reattachment to another guest or sink. No revival after Worker termination,
rebind, live restart, authentication of arbitrary ports, or durable ACK is
provided. The existing Worker stop/ticket convention is unchanged.

## Effect and limits

The actual external effect is the in-memory inbox record of the accepted
prefix. One append commits the byte prefix and exact terminal receipt together;
`read()` exposes only those committed bytes, not unaccepted suffixes or any
request staging. Connecting another terminal later is a different effect and
is not made exactly-once by this protocol. The inbox is bounded by record count
and retained exact-receipt bytes. `full` refuses to append; it never synthesizes
a short result, cancels, switches to a plain callback, or restarts the guest.
A silent/broken link similarly leaves the operation unresolved. `close()` on a
pending or unprepared cold stop refuses. This avoids any implicit continuation
under an unknown effect. There is no durability, liveness, or performance claim.
