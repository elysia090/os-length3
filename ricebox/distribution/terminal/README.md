# Native terminal attachment

`prompt attach FD` connects the frontend terminal to a guest PTY master the
caller already holds. It copies input and output, propagates window size, and
restores the frontend terminal state on exit. It starts no process.

The OCI runner creates the guest terminal and sends its master through the
console socket. The caller passes its copy as an inherited descriptor
(`FD >= 3`). The helper owns and closes that descriptor; the caller still
owns the guest process. The two bounded queues permit simultaneous input
and output under backpressure.

From the repository root, on Linux:

```sh
cargo build --locked --release --manifest-path ricebox/distribution/terminal/Cargo.toml
sh ricebox/distribution/terminal/test/prompt.sh
```

The distribution owner distinguishes a guest's normal exit (drain the terminal, keep the guest
status) from an explicit stop (reap the guest and ask the holder to restore the frontend). To check
that boundary with a controlled guest and two real PTYs, without claiming an OCI console handoff,
run `node --test ricebox/distribution/verification/test/prompt-owner.integration.ts` on Linux
with Node 22+, Rust and Python 3.

The desktop package installs the same helper as a sidecar. The
[machine's terminal test](../verification/guest/terminal.sh) runs the same check
with the terminals of the Linux a page boots.
