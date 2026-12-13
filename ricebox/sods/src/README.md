# Sods source

Sods runs an x86-64 Linux process in WebAssembly. A compiled module may be reused; a process's CPU state, memory and permissions belong to its owner. See the [package contract](../README.md) for supported instructions, system calls and limits.

| Start here | Responsibility |
| --- | --- |
| [JavaScript entry](index.mjs), [resident host](engine.mjs), [Wasm ABI](abi.rs) and [host I/O](abi/transport.rs) | Choose a reusable image or a direct launch, create the private instance, and transfer bytes and output. The host does not execute guest instructions. |
| [Input reader](source.rs), [ELF layout](elf.rs), [process entry](runtime.rs) | Read the declared file ranges, validate load segments and permissions, then place the image and build its initial state. A file offset is not a guest address. |
| [Guest memory](memory.rs), [page map](memory/page_table.rs), [span index](cache.rs) | Own pages, mappings and their generations. Check access before use; writes and remaps invalidate the affected instruction dependencies. |
| [Instruction fetch](fetch.rs), [x86 decode](x86.rs), [rule table](rule.rs), [execution](execute.rs) | Decode required bytes at candidate starts, reuse decoded instruction shapes and update CPU state. A rule is not permission to execute the same bytes for another owner. |
| [Initial code](tier/entry.rs), [program image](program.rs) | Discover bounded reachable starts, emit directly linked Wasm functions and validate their executable spans on each owner. |
| [Control flow](region.rs), [Wasm emission](tier.rs), [compiled entries](code.rs) | Record reached edges, emit code for eligible regions, and validate cached entries before dispatch. |
| [Linux calls](linux.rs), [open files](fs.rs) | Implement process-visible I/O, descriptor state and errors. The embedding receives only the bytes offered at an output boundary. |

The [full-machine target](machine/README.md) models physical RAM, paging and hardware devices. It is separate from the Linux process engine and is not part of the ordinary npm package.

Run `make package` from the package root to build the ordinary SDK. The [test tree](../test/README.md) holds the host, native and Worker checks.
