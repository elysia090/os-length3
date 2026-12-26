NODE ?= node
CHECK_TIMEOUT ?= 120s
BUILD ?= $(abspath ../../target/sods)
empty :=
space := $(empty) $(empty)
ABS_BUILD = $(if $(filter /%,$(firstword $(BUILD))),$(BUILD),$(CURDIR)/$(BUILD))
WASM_TARGET = $(subst $(space),\$(space),$(BUILD))/sods.wasm
NATIVE_TESTS = $(filter-out test/browser-worker.test.mjs,$(sort $(wildcard test/*.test.mjs test/*.test.ts))) ../tslinux/test/file-process.test.mjs ../tslinux/test/launch-input.test.mjs ../tslinux/test/mapped-task-stop.test.mjs test/runtime/devices.test.ts test/runtime/verified-cut.test.ts test/runtime/saved-machine.test.ts test/runtime/prepared-machine.test.ts

.DEFAULT_GOAL := compiler
.PHONY: check-proof diagnose-debian check-debian check-debian-direct
check-proof:
	cd proof && lake --no-cache --wfail build
	cd proof && lake env lean -DwarningAsError=true ../test/proof.lean
	cd proof && lake env lean --run Execution.lean 7 8

diagnose-debian: compiler
	@test -n "$(DEBIAN_INPUTS)" || { echo 'Set DEBIAN_INPUTS to the verified installer directory' >&2; exit 2; }
	python3 test/debian/verify.py "$(DEBIAN_INPUTS)"
	SODS_WASM="$(CURDIR)/compiler.wasm" "$(NODE)" test/debian/probe.mjs "$(DEBIAN_INPUTS)"

# Full COM1 exchange. The observer authenticates the inputs and requires
# a fresh capture, so a previous successful run cannot satisfy this test.
DEBIAN_SERIAL ?= $(DEBIAN_INPUTS)/sods.serial
check-debian: compiler
	@test -n "$(DEBIAN_INPUTS)" || { echo 'Set DEBIAN_INPUTS to the verified installer directory' >&2; exit 2; }
	SODS_WASM="$(CURDIR)/compiler.wasm" python3 test/debian/reference.py "$(DEBIAN_INPUTS)" "$(DEBIAN_SERIAL)" --sods

check-debian-direct: compiler
	@test -n "$(DEBIAN_INPUTS)" || { echo 'Set DEBIAN_INPUTS to the prepared boot directory' >&2; exit 2; }
	SODS_WASM="$(CURDIR)/compiler.wasm" python3 test/debian/reference.py "$(DEBIAN_INPUTS)" "$(DEBIAN_SERIAL)" --direct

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

# Optional Direct distribution. Keep the public compiler and package intact.
.PHONY: direct-compiler
direct-compiler: $(WASM_TARGET)
	@set -eu; out="$(ABS_BUILD)/sods-direct.wasm"; \
	  tmp=$$(mktemp "$$out.XXXXXX"); trap 'rm -f "$$tmp"' EXIT; \
	  "$(NODE)" src/build/compiler.ts "$(ABS_BUILD)/wasm32-unknown-unknown/release/sods.wasm" \
	    "$$tmp" "$(ABS_BUILD)/catalog-index.wasm" --direct; \
	  chmod 644 "$$tmp"; mv -f "$$tmp" "$$out"

.PHONY: check-startup runtime-test-fixtures
runtime-test-fixtures:
	$(MAKE) -f src/build/compiler.mk test-fixtures
check-startup: direct-compiler runtime-test-fixtures
	SODS_WASM="$(ABS_BUILD)/sods.wasm" SODS_DIRECT_WASM="$(ABS_BUILD)/sods-direct.wasm" \
	  "$(NODE)" --test test/runtime/startup-adapter.test.ts test/runtime/fixed-direct.test.mjs

$(WASM_TARGET): FORCE_RUST_BUILD
	$(MAKE) -f src/build/compiler.mk build BUILD="$(ABS_BUILD)"
	$(materialize_public_compiler)
.PHONY: FORCE_RUST_BUILD

check: $(WASM_TARGET) runtime-test-fixtures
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
	"$(NODE)" test/runtime/emit-fixtures.ts "$(CURDIR)" --clean
	"$(NODE)" src/build/emit-sdk.ts "$(CURDIR)" --clean
	$(RM) "$(CURDIR)/compiler.wasm" "$(BUILD)/sods.wasm" "$(BUILD)/sods-direct.wasm"

# The package and compiler use the same crate. Keep both test surfaces explicit.
.PHONY: check-runtime check-runtime-package
check-runtime:
	$(MAKE) -f src/build/compiler.mk check BUILD="$(ABS_BUILD)"
check-runtime-package:
	$(MAKE) -f src/build/compiler.mk package-check BUILD="$(ABS_BUILD)"

RUNTIME_TARGETS = stock-check stock-image-check namespace-check shell-check \
	transport-check browser-check cooperative-check origin-test-fixture \
	package-acknowledged-check check-process-image-package
.PHONY: $(RUNTIME_TARGETS)
$(RUNTIME_TARGETS):
	$(MAKE) -f src/build/compiler.mk $@ BUILD="$(ABS_BUILD)"

# Additional strict SDK and entry witness check; the repository-wide gate is unchanged.
TSC ?= ../../node_modules/.bin/tsc
.PHONY: check-sdk-types
check-sdk-types:
	"$(TSC)" -p tsconfig.sdk.json
