WASM_CC ?= clang
NODE ?= node
CHECK_TIMEOUT ?= 30s
BUILD ?= $(abspath ../../target/sods)
empty :=
space := $(empty) $(empty)
WASMFLAGS = --target=wasm32 -std=c11 -Os -nostdlib -ffreestanding -fno-builtin -Wall -Wextra -Werror
LINKFLAGS = -Wl,--no-entry,--export-memory,--strip-all
SOURCES = src/source.c src/elf.c src/x86.c src/address.c src/arena.c src/heap.c src/mapping.c src/mapping-runs.c src/integer.c src/multiply.c src/divide.c src/xmm.c src/module.c src/fragment.c src/process.c src/syscall.c src/descriptors.c src/namespace.c src/path.c src/file.c src/vector-write.c src/sigmask.c src/sigaction.c src/uts.c src/usercopy.c src/string-memory.c src/repeat-move.c src/calls.c src/starts.c src/targets.c src/translate.c
NATIVE_TESTS = $(filter-out test/browser-worker.test.mjs,$(wildcard test/*.test.mjs)) ../tslinux/test/file-process.test.mjs

.PHONY: check check-files-package clean package package-check
$(BUILD)/sods.wasm: $(SOURCES) src/translate.h src/wasm.h src/namespace.h
	mkdir -p $(BUILD)
	$(WASM_CC) $(WASMFLAGS) $(SOURCES) $(LINKFLAGS) -o $@

check: $(BUILD)/sods.wasm
	@set -eu; \
	limit=$$(prlimit --pid $$$$ --core --noheadings --output=HARD --raw); \
	if [ "$$limit" != 0 ]; then limit=1; fi; \
	SODS_WASM="$(abspath $<)" prlimit --core="$$limit:$$limit" -- timeout --kill-after=2s $(CHECK_TIMEOUT) $(NODE) --test $(NATIVE_TESTS)

package: $(BUILD)/sods.wasm
	$(NODE) package/pack.mjs "$(abspath $<)" "$(abspath $(BUILD))"

package-check: package
	SODS_PACKAGE_DIR="$(abspath $(BUILD))" $(NODE) --test package/install.test.mjs

# Requires the unmodified executable from the pinned Ricebox root and an
# installed Chromium. Fails on missing inputs; never substitutes a fixture.
check-files-package: $(BUILD)/sods.wasm
	SODS_WASM="$(abspath $<)" $(NODE) ../tslinux/test/packaged-files.mjs "$(BUSYBOX_ELF)"

clean:
	$(RM) "$(BUILD)/sods.wasm" "$(BUILD)/machine-memory.wasm" "$(BUILD)/kvm-read"

# Independent full-machine physical memory. The default userspace compiler,
# distribution and consumer routes do not use this artifact.
MACHINE_MEMORY = $(subst $(space),\$(space),$(BUILD))/machine-memory.wasm
$(MACHINE_MEMORY): src/machine/ram.c src/machine/paging.c src/machine/memory.h
	mkdir -p "$(BUILD)"
	$(WASM_CC) $(WASMFLAGS) src/machine/ram.c src/machine/paging.c -Wl,--no-entry,--strip-all -o "$@"

.PHONY: machine-memory check-machine-memory check-machine-kvm
machine-memory: $(MACHINE_MEMORY)
check-machine-memory: $(MACHINE_MEMORY)
	MACHINE_MEMORY="$$(cd "$(BUILD)" && pwd -P)/machine-memory.wasm" $(NODE) --test test/machine/memory.test.mjs
check-machine-kvm: $(MACHINE_MEMORY)
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror test/machine/kvm-read.c -o "$(BUILD)/kvm-read"
	MACHINE_MEMORY="$$(cd "$(BUILD)" && pwd -P)/machine-memory.wasm" KVM_READ="$$(cd "$(BUILD)" && pwd -P)/kvm-read" $(NODE) --test test/machine/kvm.test.mjs
