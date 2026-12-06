# Standalone Ricebox execution

Ricebox has two independent paths off a host OS. They meet at the software workload, not at a shared instruction set.

| Path | Responsibility | First executable evidence |
| --- | --- | --- |
| `ricebox/baremetal/` | Boot an x86-64 machine via UEFI. Once firmware boot services have ended, the platform owns its memory and console. | Boot a reproducible image in QEMU/OVMF; observe a RAM write/read and a serial result **after** a successful `ExitBootServices`. |
| `ricebox/wasmcpu/` | Execute specified WebAssembly Core semantics with a small sequential core. Module loading and application services are not new CPU instructions. | Run the same unmodified, explicitly admitted Wasm module on a standard engine and on simulated RTL. Compare values, memory effects and traps; reject unsupported modules before execution. |

The two first witnesses above do not by themselves run Cozaic, Sods or Linux. Separate bounded Cozaic workloads now run [after UEFI handoff](baremetal/) and [in Wasm CPU RTL simulation](wasmcpu/cozaic/). Sods and Linux remain unverified on these paths. Cozaic compiling C to x86-64 ELF and Sods translating x86 are software responsibilities. Running the translator module alone does not run a translated guest: its memory and host imports also need an owner. Muk and a guest kernel remain software rather than CPU features.

## Acceptance beyond the first witnesses

1. On the bare-metal path, run a named, unmodified Ricebox workload after firmware handoff and record its output, inputs and environment. An emulator result is not a physical-PC result.
2. On the Wasm path, record the actual Wasm features, imports, exports and memory requirements of pinned Cozaic and Sods workloads. Cover each missing requirement or reject it explicitly. Qualify the workloads by their observable result, not merely by successful module validation.
3. Keep guest compatibility separate from host bring-up and from physical timing. A completed RTL simulation says nothing about board clock speed or a complete Linux boot.
