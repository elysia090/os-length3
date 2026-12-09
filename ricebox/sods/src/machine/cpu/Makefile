# Invoke from ricebox/sods/. Reuse the canonical offline compiler flags and
# quote BUILD exactly as the top-level build does; do not change the ELF target.
include Makefile
CORE_MODULE = $(subst $(space),\$(space),$(BUILD))/machine-cpu.wasm
CORE_SOURCES = src/machine/ram.c src/machine/paging.c src/machine/access.c $(addprefix src/machine/cpu/,state.c segments.c control.c flags.c compile.c cache.c dependencies.c page-mode.c string.c rmw.c io.c irq.c) $(addprefix src/machine/legacy/,clock.c pic.c pit.c) $(addprefix src/machine/devices/,receipts.c uart.c)
CORE_EPOCH_WITNESS = $(subst $(space),\$(space),$(BUILD))/machine-epoch-witness.wasm
CORE_HEADERS = src/machine/devices/ports.h src/machine/cpu/core.h src/machine/cpu/writes.h src/machine/cpu/cell.h src/machine/cpu/cache.h src/machine/cpu/dependencies.h src/machine/legacy/legacy.h src/machine/cpu/page-mode.h src/machine/memory.h src/wasm.h src/translate.h
$(CORE_MODULE): $(CORE_SOURCES) $(CORE_HEADERS)
	mkdir -p "$(BUILD)"
	$(WASM_CC) $(WASMFLAGS) -DSODS_MACHINE_CPU $(CORE_SOURCES) -Wl,--no-entry,--strip-all,--export-table,--growable-table -o "$@"
$(CORE_EPOCH_WITNESS): $(CORE_SOURCES) $(CORE_HEADERS) test/machine/cpu/epoch-limit.c
	mkdir -p "$(BUILD)"
	$(WASM_CC) $(WASMFLAGS) -DSODS_MACHINE_CPU $(CORE_SOURCES) test/machine/cpu/epoch-limit.c -Wl,--no-entry,--strip-all,--export-table,--growable-table -o "$@"
.PHONY: machine-cpu check-machine-cpu check-machine-cpu-kvm
machine-cpu: $(CORE_MODULE)
check-machine-cpu: $(CORE_MODULE) $(CORE_EPOCH_WITNESS)
	MACHINE_CPU_EPOCH_WITNESS="$$(cd "$(BUILD)" && pwd -P)/machine-epoch-witness.wasm" MACHINE_CPU="$$(cd "$(BUILD)" && pwd -P)/machine-cpu.wasm" $(NODE) --test test/machine/cpu/core.test.mjs test/machine/cpu/retirement.test.mjs test/machine/cpu/code-life.test.mjs test/machine/cpu/legacy-clock.test.mjs test/machine/cpu/device-traffic.test.mjs test/machine/cpu/board.test.mjs test/machine/cpu/proof-bridge.test.mjs
check-machine-cpu-kvm: $(CORE_MODULE)
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror test/machine/cpu/kvm-core.c -o "$(BUILD)/kvm-core"
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror test/machine/cpu/native-string.c -o "$(BUILD)/native-string"
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror test/machine/cpu/kvm-legacy-irq.c -o "$(BUILD)/kvm-legacy-irq"
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror test/machine/cpu/kvm-uart.c -lutil -o "$(BUILD)/kvm-uart"
	KVM_UART="$$(cd "$(BUILD)" && pwd -P)/kvm-uart" KVM_LEGACY_IRQ="$$(cd "$(BUILD)" && pwd -P)/kvm-legacy-irq" NATIVE_STRING="$$(cd "$(BUILD)" && pwd -P)/native-string" MACHINE_CPU="$$(cd "$(BUILD)" && pwd -P)/machine-cpu.wasm" KVM_CORE="$$(cd "$(BUILD)" && pwd -P)/kvm-core" $(NODE) --test test/machine/cpu/core-kvm.test.mjs test/machine/cpu/retirement-kvm.test.mjs test/machine/cpu/repeat-order-kvm.test.mjs test/machine/cpu/code-life-kvm.test.mjs test/machine/cpu/legacy-clock-kvm.test.mjs test/machine/cpu/device-traffic-kvm.test.mjs test/machine/cpu/board-kvm.test.mjs test/machine/cpu/proof-bridge-kvm.test.mjs

.PHONY: check-machine-proof
LEAN ?= lean
check-machine-proof: $(CORE_MODULE)
	LEAN="$(LEAN)" sh src/machine/proof/check.sh "$$(cd "$(BUILD)" && pwd -P)/machine-proof"
	MACHINE_CPU="$$(cd "$(BUILD)" && pwd -P)/machine-cpu.wasm" $(NODE) test/machine/cpu/check-projection.mjs "$$(cd "$(BUILD)" && pwd -P)/machine-proof/expected.trace"
