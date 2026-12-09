WASM_CC ?= clang
NODE ?= node
CHECK_TIMEOUT ?= 30s
BUILD ?= $(abspath ../../target/sods)
empty :=
space := $(empty) $(empty)
WASM_TARGET = $(subst $(space),\$(space),$(BUILD))/sods.wasm
WASMFLAGS = --target=wasm32 -std=c11 -Os -nostdlib -ffreestanding -fno-builtin -Wall -Wextra -Werror
LINKFLAGS = -Wl,--no-entry,--export-memory,--strip-all
SOURCES = src/source.c src/elf.c src/x86.c src/address.c src/arena.c src/heap.c src/mapping.c src/mapping-runs.c src/integer.c src/multiply.c src/divide.c src/xmm.c src/module.c src/mapped-core.c src/fp64.c src/fragment.c src/process.c src/syscall.c src/descriptors.c src/namespace.c src/path.c src/file.c src/vector-write.c src/sigmask.c src/sigaction.c src/uts.c src/usercopy.c src/string-memory.c src/repeat-move.c src/calls.c src/starts.c src/targets.c src/translate.c
NATIVE_TESTS = $(filter-out test/browser-worker.test.mjs,$(wildcard test/*.test.mjs)) ../tslinux/test/file-process.test.mjs

.PHONY: compiler check check-files-package clean package package-check
compiler: $(WASM_TARGET)

$(WASM_TARGET): $(SOURCES) src/translate.h src/wasm.h src/namespace.h
	mkdir -p "$(BUILD)"
	$(WASM_CC) $(WASMFLAGS) $(SOURCES) $(LINKFLAGS) -o "$@"

check: $(WASM_TARGET)
	@set -eu; \
	limit=$$(prlimit --pid $$$$ --core --noheadings --output=HARD --raw); \
	if [ "$$limit" != 0 ]; then limit=1; fi; \
	SODS_WASM="$$(cd "$(BUILD)" && pwd -P)/sods.wasm" prlimit --core="$$limit:$$limit" -- timeout --kill-after=2s $(CHECK_TIMEOUT) $(NODE) --test $(NATIVE_TESTS)

package: $(WASM_TARGET)
	$(NODE) package/pack.mjs "$$(cd "$(BUILD)" && pwd -P)/sods.wasm" "$$(cd "$(BUILD)" && pwd -P)"

package-check: package
	SODS_PACKAGE_DIR="$$(cd "$(BUILD)" && pwd -P)" $(NODE) --test package/install.test.mjs

.PHONY: check-mapped-compiler-abi
check-mapped-compiler-abi: package
	@test -n "$(PREVIOUS_SODS_WASM)" || { echo "Set PREVIOUS_SODS_WASM to the pinned prior compiler (see EXECUTABLE-LIFETIME.md)" >&2; exit 1; }
	SODS_PREVIOUS_COMPILER="$$(realpath "$(PREVIOUS_SODS_WASM)")" SODS_PACKAGE_DIR="$$(cd "$(BUILD)" && pwd -P)" $(NODE) --test package/install.test.mjs

# Requires the unmodified executable from the pinned Ricebox root and an
# installed Chromium. Fails on missing inputs; never substitutes a fixture.
check-files-package: $(WASM_TARGET)
	SODS_WASM="$$(cd "$(BUILD)" && pwd -P)/sods.wasm" $(NODE) ../tslinux/test/packaged-files.mjs "$(BUSYBOX_ELF)"

.PHONY: check-executable-lifetime
check-executable-lifetime: $(WASM_TARGET)
	SODS_WASM="$<" timeout --kill-after=2s 120s $(NODE) ../tslinux/test/executable-lifetime.mjs "$(JQ_ELF)" "$(MUSL_CC)" "$(MUSL_LIBC)"

.PHONY: check-process-abi
check-process-abi: $(WASM_TARGET)
	SODS_WASM="$<" timeout --kill-after=2s 120s $(NODE) ../tslinux/test/process-abi.mjs "$(MUSL_CC)" "$(BASH_ELF)"

.PHONY: check-granted-libraries
check-granted-libraries: $(WASM_TARGET)
	SODS_WASM="$<" $(NODE) ../tslinux/test/granted-libraries.mjs "$(LIBC_PROFILE)" "$(DYNAMIC_ROOT)"

.PHONY: check-process-image
check-process-image: $(WASM_TARGET)
	SODS_WASM="$<" $(NODE) ../tslinux/test/process-image.mjs "$(JQ_ELF)"

.PHONY: check-original-tls check-mapped-fp
check-original-tls: $(WASM_TARGET)
	SODS_WASM="$<" $(NODE) ../tslinux/test/original-tls.mjs jq "$(JQ_ELF)"
	SODS_WASM="$<" $(NODE) ../tslinux/test/original-tls.mjs rg "$(RG_ELF)"
check-mapped-fp: $(WASM_TARGET)
	SODS_WASM="$<" $(NODE) test/mapped-fp-oracle.mjs

clean:
	$(RM) "$(BUILD)/sods.wasm" "$(BUILD)/machine-memory.wasm" "$(BUILD)/kvm-read" "$(BUILD)/kvm-access"

# Independent full-machine physical memory. The default userspace compiler,
# distribution and consumer routes do not use this artifact.
MACHINE_MEMORY = $(subst $(space),\$(space),$(BUILD))/machine-memory.wasm
$(MACHINE_MEMORY): src/machine/ram.c src/machine/paging.c src/machine/access.c src/machine/memory.h
	mkdir -p "$(BUILD)"
	$(WASM_CC) $(WASMFLAGS) src/machine/ram.c src/machine/paging.c src/machine/access.c -Wl,--no-entry,--strip-all -o "$@"

.PHONY: machine-memory check-machine-memory check-machine-kvm
machine-memory: $(MACHINE_MEMORY)
check-machine-memory: $(MACHINE_MEMORY)
	MACHINE_MEMORY="$$(cd "$(BUILD)" && pwd -P)/machine-memory.wasm" $(NODE) --test test/machine/memory.test.mjs test/machine/access.test.mjs
check-machine-kvm: $(MACHINE_MEMORY)
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror test/machine/kvm-read.c -o "$(BUILD)/kvm-read"
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror test/machine/kvm-access.c -o "$(BUILD)/kvm-access"
	MACHINE_MEMORY="$$(cd "$(BUILD)" && pwd -P)/machine-memory.wasm" KVM_ACCESS="$$(cd "$(BUILD)" && pwd -P)/kvm-access" KVM_READ="$$(cd "$(BUILD)" && pwd -P)/kvm-read" $(NODE) --test test/machine/kvm.test.mjs test/machine/kvm-access.test.mjs
