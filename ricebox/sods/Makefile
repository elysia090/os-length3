WASM_CC ?= clang
NODE ?= node
CHECK_TIMEOUT ?= 30s
BUILD ?= $(abspath ../../target/sods)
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
	$(RM) $(BUILD)/sods.wasm
