# Cozaic tests

Start with the [reproduction guide](../docs/reproduce.md). It lists
required inputs, runnable entry points and the limits of each claim.
Tests are organized by the primary contract they exercise.

| Directory | Contract |
| --- | --- |
| [`cli/`](cli/) | Native options, diagnostics, output publication and dependency files. |
| [`preprocess/`](preprocess/) | Source phases, directives, file identity, include search, macros and physical locations. |
| [`language/`](language/) | Parsing, types, values and effects. [`check.py`](language/check.py) needs only a C compiler. |
| [`random/`](random/) | Generated programs compared with a reference compiler, and the native host with the Wasm module. |
| [`abi/`](abi/README.md) | Independent GCC linking, ELF inspection, AMD64 calls, numeric facilities, runtime and bootstrap. |
| [`browser/`](browser/) | Real Chrome Workers, import checks, byte parity and native-oracle replay. |
| [`fixtures/`](fixtures/) | Shared source inputs and independent drivers. |
| [`perf/`](perf/) | Timing harnesses and experiment records. |

A test that requires an explicitly pinned comparison binary is not a
prerequisite for the local smoke check. Keep fixture paths, Make target
names and diagnostic coordinates intact: they are observed inputs and
outputs, not examples of host-side filename style.
