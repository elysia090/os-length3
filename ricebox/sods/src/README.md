# Read a Sods launch

Start at [`createElfRunner`](index.mjs) for a new process or
[`createImageCompiler`](index.mjs) for a reusable image. Both end at
[`Engine::run`](execution/runtime/mod.rs). The call graph below follows a direct launch.

| Step | Code to read | What crosses the boundary |
| --- | --- | --- |
| Admit the ELF | [`feedSource`](index.mjs), [source reader](process/elf_source.rs), [ELF validation](process/elf.rs) | File ranges and load segments become an owner-local address space. File offsets are not guest addresses. |
| Choose an entry | [direct admission](abi/program.rs), [register prefix](execution/entry/resident.rs), [entry graph](execution/entry/mod.rs) | A straight-line register prefix ending at a syscall can run without compiling a separate entry module. |
| Start the process | [program ABI](abi/program.rs), [runtime](execution/runtime/mod.rs), [CPU state](cpu/mod.rs) | The owner receives the initial PC, stack, and register state. |
| Fetch and execute | [memory](memory/mod.rs), [instruction fetch](cpu/fetch.rs), [decoder](cpu/decode.rs), [instruction interpreter](execution/interpreter.rs) | Fetch checks executable bytes. A decoded rule is not permission to use those bytes in another process. |
| Prepare faster code | [control-flow graph](compiler/region.rs), [Wasm emitter](compiler/wasm/mod.rs), [compiled entries](execution/compiled_code/mod.rs) | Observed edges become a plan. Its code request is bound only after the owner rechecks the dependencies. |
| Join a closed lap | [handoff admission](execution/runtime/handoff.rs), [source versions](execution/compiled_code/handoff.rs), [linear lap](compiler/wasm/register_block/handoff_lap.rs), [branching lap](compiler/wasm/register_block/handoff_diamond.rs), [DEC/JNZ emission](compiler/wasm/register_block/dec_jnz.rs) | The owner can replace a loop header without removing its other entry addresses. |
| Return or write | [Linux calls](process/syscalls.rs), [file descriptions](process/files.rs), [host transport](abi/transport.rs), [SDK driver](launch.mjs) | Synchronous output commits the accepted byte count, CPU effects, and retirement before an asynchronous host turn. |

## Who owns what

- [`Memory`](memory/mod.rs) owns frames and page mappings. The [memory indexes](memory/index/mod.rs)
  include `SpanIndex`, which tracks instruction dependencies through writes and remaps,
  and `RelImage`, a shared table keyed by relative image address.
- [`Code`](execution/compiled_code/mod.rs) owns published executable versions. A shared compiled module
  carries code, not a process's permissions or CPU state.
- The [host adapter](engine.mjs) moves bytes and services compilation requests.
  It does not implement x86 instructions or guest syscalls.

Read the [process contract](process.md) for observable behavior and
[compilation](compilation.md) for publication and stop boundaries.
The [test map](../test/README.md) points to the native oracle and SDK checks.
The [full-machine target](machine/README.md) is separate and is not in the
ordinary userspace package.
