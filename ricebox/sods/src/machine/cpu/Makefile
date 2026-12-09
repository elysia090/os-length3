# Invoke from ricebox/sods/. Reuse the canonical offline compiler flags and
# quote BUILD exactly as the top-level build does; do not change the ELF target.
include Makefile
CORE_MODULE = $(subst $(space),\$(space),$(BUILD))/machine-cpu.wasm
CORE_SOURCES = src/machine/ram.c src/machine/paging.c src/machine/access.c $(addprefix src/machine/cpu/,state.c segments.c control.c flags.c compile.c cache.c page-mode.c)
$(CORE_MODULE): $(CORE_SOURCES) src/machine/cpu/core.h src/machine/cpu/writes.h src/machine/cpu/cache.h src/machine/cpu/page-mode.h src/machine/memory.h src/wasm.h src/translate.h
	mkdir -p "$(BUILD)"
	$(WASM_CC) $(WASMFLAGS) -DSODS_MACHINE_CPU $(CORE_SOURCES) -Wl,--no-entry,--strip-all,--export-table,--growable-table -o "$@"
.PHONY: machine-cpu check-machine-cpu check-machine-cpu-kvm
machine-cpu: $(CORE_MODULE)
check-machine-cpu: $(CORE_MODULE)
	MACHINE_CPU="$$(cd "$(BUILD)" && pwd -P)/machine-cpu.wasm" $(NODE) --test test/machine/cpu/core.test.mjs
check-machine-cpu-kvm: $(CORE_MODULE)
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror test/machine/cpu/kvm-core.c -o "$(BUILD)/kvm-core"
	MACHINE_CPU="$$(cd "$(BUILD)" && pwd -P)/machine-cpu.wasm" KVM_CORE="$$(cd "$(BUILD)" && pwd -P)/kvm-core" $(NODE) --test test/machine/cpu/core-kvm.test.mjs
