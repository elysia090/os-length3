# Ricebox

Ricebox runs a small Linux system anywhere: on a Linux computer through that
computer's own kernel, and in a browser page or in Node through an unmodified
Linux kernel on an x86-64 machine made of WebAssembly. The same root and the
same container program are used in both places. Nothing here knows the product
that uses it.

| You want to | Start with |
| --- | --- |
| Put a shell, or any Linux program, in a page | [Distribution](distribution/) |
| Run one x86-64 program or a kernel as WebAssembly | [Sods](sods/) |
| Run an OCI bundle on Linux with one small binary | [Muk](muk/) |
| Compile C to a Linux x86-64 object, on Linux or in a page | [Cozaic](cozaic/) |
| Show a terminal, or a guest's window, in a page | [Everyday](everyday/) |

## Parts

Each folder is built, tested and used by itself. The third column is all that
it takes from the others.

| Folder | What it is | Takes |
| --- | --- | --- |
| [`distribution/`](distribution/) | The root: pinned packages, the native archive, the web layers, and what loads and runs them | Sods, Muk, `host/`, `toolchain/` and the commands below; its starter page, Everyday |
| [`sods/`](sods/) | x86-64 executed as WebAssembly, the devices of its machine, and the Linux it boots | `toolchain/`, and Muk's first program for the Linux images it builds |
| [`muk/`](muk/) | The container, on a computer's Linux and in the machine | `toolchain/` |
| [`cozaic/`](cozaic/) | The C compiler | |
| [`everyday/`](everyday/) | The look, the window and the terminal a person sees | |
| [`you/`](you/) | Commands of the root: directory history and tree search | `toolchain/` |
| [`otter/`](otter/) | A command of the root that shows help, the catalog of pinned packages, and a workload meter | `toolchain/` |
| [`cowboy/`](cowboy/) | The guest's network adapters and the relay protocol (not offered yet) | Types of Sods |
| [`prompt/`](prompt/) | Which shell to start when no command was asked for, and the system console's first program | |
| [`toolchain/`](toolchain/) | Headers and the build script of the freestanding C programs | |
| [`host/`](host/platform.ts) | What a page and Node both offer: byte ranges and a hash | |

[`docs/STRUCTURE.md`](../docs/STRUCTURE.md) says who may depend on whom, and
[`docs/runtime-foundation.md`](../docs/runtime-foundation.md) what happens
when a program of a root runs.
