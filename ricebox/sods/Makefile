WASM_CC ?= clang
NODE ?= node
CHECK_TIMEOUT ?= 30s
BUILD ?= $(abspath ../../target/sods)
empty :=
space := $(empty) $(empty)
ABS_BUILD = $(if $(filter /%,$(firstword $(BUILD))),$(BUILD),$(CURDIR)/$(BUILD))
WASM_TARGET = $(subst $(space),\$(space),$(BUILD))/sods.wasm
WASMFLAGS = --target=wasm32 -std=c11 -Os -nostdlib -ffreestanding -fno-builtin -Wall -Wextra -Werror
NATIVE_TESTS = $(filter-out test/browser-worker.test.mjs,$(wildcard test/*.test.mjs)) ../tslinux/test/file-process.test.mjs ../tslinux/test/launch-input.test.mjs

.PHONY: compiler check check-files-package clean package package-check
# The public package names compiler.wasm. Materialize the same completed Rust
# bytes for running directly from the source tree; neither case looks for an
# alternate compiler. Never leave a partially copied compiler visible.
define materialize_public_compiler
	@set -eu; src="$(ABS_BUILD)/sods.wasm"; out="$(CURDIR)/compiler.wasm"; \
	  if ! cmp -s "$$src" "$$out"; then \
	    tmp=$$(mktemp "$$out.XXXXXX"); trap 'rm -f "$$tmp"' EXIT; \
	    cp "$$src" "$$tmp"; chmod 644 "$$tmp"; mv -f "$$tmp" "$$out"; \
	  fi
endef
compiler: $(WASM_TARGET)

$(WASM_TARGET): FORCE_RUST_BUILD
	$(MAKE) -f src/build/compiler.mk build BUILD="$(ABS_BUILD)"
	$(materialize_public_compiler)
.PHONY: FORCE_RUST_BUILD

check: $(WASM_TARGET)
	@set -eu; \
	limit=$$(prlimit --pid $$$$ --core --noheadings --output=HARD --raw); \
	if [ "$$limit" != 0 ]; then limit=1; fi; \
	SODS_WASM="$$(cd "$(BUILD)" && pwd -P)/sods.wasm" prlimit --core="$$limit:$$limit" -- timeout --kill-after=2s $(CHECK_TIMEOUT) $(NODE) --test $(NATIVE_TESTS)

# All public goals consume this one completed build. The ACK profile adds its
# own feature binary and never writes the regular compiler or package.
package: $(WASM_TARGET)
	$(MAKE) -f src/build/compiler.mk package-from-compiler BUILD="$(ABS_BUILD)"

.PHONY: package-acknowledged
package-acknowledged: $(WASM_TARGET)
	$(MAKE) -f src/build/compiler.mk package-acknowledged-from-compiler BUILD="$(ABS_BUILD)"

package-check: package
	SODS_PACKAGE_DIR="$$(cd "$(BUILD)" && pwd -P)" $(NODE) --test test/package/install.test.ts

.PHONY: check-mapped-compiler-abi
check-mapped-compiler-abi: package
	@test -n "$(PREVIOUS_SODS_WASM)" || { echo "Set PREVIOUS_SODS_WASM to the pinned prior compiler (see the pinned digest in test/package/install.test.ts)" >&2; exit 1; }
	SODS_PREVIOUS_COMPILER="$$(realpath "$(PREVIOUS_SODS_WASM)")" SODS_PACKAGE_DIR="$$(cd "$(BUILD)" && pwd -P)" $(NODE) --test test/package/install.test.ts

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
check-process-image: $(WASM_TARGET) package
	SODS_WASM="$<" $(NODE) ../tslinux/test/process-image.mjs "$(JQ_ELF)"
	SODS_PACKAGE_DIR="$$(cd "$(BUILD)" && pwd -P)" $(NODE) test/package/regular-file-execution.ts "$(JQ_ELF)" static-image

.PHONY: check-original-tls check-mapped-fp
check-original-tls: $(WASM_TARGET)
	SODS_WASM="$<" $(NODE) ../tslinux/test/original-tls.mjs jq "$(JQ_ELF)"
	SODS_WASM="$<" $(NODE) ../tslinux/test/original-tls.mjs rg "$(RG_ELF)"
check-mapped-fp: $(WASM_TARGET)
	SODS_WASM="$<" $(NODE) test/mapped-fp-oracle.mjs

clean:
	$(RM) "$(CURDIR)/compiler.wasm" "$(BUILD)/sods.wasm" "$(BUILD)/machine-memory.wasm" "$(BUILD)/kvm-read" "$(BUILD)/kvm-access"

# Independent full-machine physical memory. The default userspace compiler,
# distribution and consumer routes do not use this artifact.
MACHINE_MEMORY = $(subst $(space),\$(space),$(BUILD))/machine-memory.wasm
$(MACHINE_MEMORY): src/machine/ram.c src/machine/paging.c src/machine/access.c src/machine/memory.h src/machine/cpu/writes.h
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

# The package and compiler use the same crate. Keep both test surfaces explicit.
.PHONY: check-runtime check-runtime-package
check-runtime:
	$(MAKE) -f src/build/compiler.mk check BUILD="$(ABS_BUILD)"
check-runtime-package:
	$(MAKE) -f src/build/compiler.mk package-check BUILD="$(ABS_BUILD)"

RUNTIME_TARGETS = stock-check stock-image-check namespace-check shell-check \
	transport-check browser-check cooperative-check origin-test-fixture \
	protected-machine protected-machine-check protected-machine-kvm \
	protected-irq-boundary protected-irq-boundary-check \
	protected-supervisor-package protected-supervisor-package-check \
	package-acknowledged-check check-process-image-package
.PHONY: $(RUNTIME_TARGETS)
$(RUNTIME_TARGETS):
	$(MAKE) -f src/build/compiler.mk $@ BUILD="$(ABS_BUILD)"
