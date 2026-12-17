ROOT := $(CURDIR)/
BUILD ?= $(ROOT)build
CARGO ?= cargo
RUSTC ?= rustc
NODE ?= node
RAW := $(BUILD)/wasm32-unknown-unknown/release/sods.wasm
WASM := $(BUILD)/sods.wasm
ORIGIN_FIXTURES := $(BUILD)/test-fixtures/origin
.DEFAULT_GOAL := build
.PHONY: build check clean sdk-source test-fixtures
sdk-source:
	"$(NODE)" "$(ROOT)src/build/emit-sdk.ts" "$(ROOT)"
test-fixtures: sdk-source
	"$(NODE)" "$(ROOT)test/runtime/emit-fixtures.ts" "$(ROOT)"
build: sdk-source
	RUSTFLAGS="-C link-arg=--export-table -C link-arg=--growable-table -C link-arg=--export=sods_lengths" "$(CARGO)" build --manifest-path "$(ROOT)Cargo.toml" --frozen --offline --release --target wasm32-unknown-unknown --target-dir "$(BUILD)"
	"$(RUSTC)" --edition=2024 --crate-name sods_directory --crate-type=cdylib --target wasm32-unknown-unknown -C opt-level=z -C lto=fat -C panic=abort -C strip=symbols -C link-arg=-zstack-size=32768 "src/catalog/index.rs" -o "$(BUILD)/catalog-index.wasm"
	"$(NODE)" "$(ROOT)src/build/compiler.ts" "$(RAW)" "$(WASM)" "$(BUILD)/catalog-index.wasm"
# Keep the fixture path in the shell: spaces in BUILD must not become
# separate Make targets. Concurrent generators publish only complete files.
.PHONY: origin-test-fixture
origin-test-fixture: build test-fixtures
	@set -eu; dest="$(ORIGIN_FIXTURES)/cold"; \
	  if test -s "$$dest"; then \
	    stale=0; for input in test/runtime/catalog-raw.test.mjs test/runtime/catalog-raw-cases.mjs test/runtime/support.mjs; do \
	      if test "$$input" -nt "$$dest"; then stale=1; fi; \
	    done; \
	    if test "$$stale" = 0; then exit 0; fi; \
	  fi; \
	  mkdir -p "$(ORIGIN_FIXTURES)"; scratch=$$(mktemp -d "$(ORIGIN_FIXTURES)/prepare.XXXXXX"); \
	  trap 'rm -rf "$$scratch"' 0; \
	  SODS_WASM="$(WASM)" CATALOG_FIXTURES="$$scratch" "$(NODE)" --test "$(ROOT)test/runtime/catalog-raw.test.mjs"; \
	  mv "$$scratch/cold" "$$dest"
check: origin-test-fixture
	SODS_WASM="$(WASM)" "$(NODE)" --test "$(ROOT)test/runtime/short-template.test.mjs"
	"$(NODE)" "$(ROOT)test/runtime/build-meter.mjs" "$(CARGO)" "$(BUILD)"
	"$(CARGO)" test --manifest-path "$(ROOT)Cargo.toml" --frozen --offline --target-dir "$(BUILD)"
	SODS_WASM="$(WASM)" SODS_SYSCALL_METER="$(BUILD)/access-meter.json" SODS_LOADER_METER="$(BUILD)/loader-meter.json" SODS_CLOCK_METER="$(BUILD)/clock-meter.json" CATALOG_FIXTURES="$(ORIGIN_FIXTURES)" "$(NODE)" --test "$(ROOT)test/runtime/wasm.test.ts" "$(ROOT)test/runtime/origin.test.mjs"
	SODS_WASM="$(WASM)" "$(NODE)" --test "$(ROOT)test/runtime/forward-copy.test.mjs"
	SODS_WASM="$(WASM)" "$(NODE)" --test "$(ROOT)test/runtime/scoped-read.test.mjs"
clean:
	"$(CARGO)" clean --manifest-path "$(ROOT)Cargo.toml" --target-dir "$(BUILD)"

.PHONY: stock-check
stock-check: build test-fixtures
	"$(NODE)" "$(ROOT)test/runtime/build-meter.mjs" "$(CARGO)" "$(BUILD)"
	SODS_WASM="$(WASM)" "$(NODE)" --test "$(ROOT)test/runtime/stock.test.mjs"

.PHONY: package package-from-compiler
package: build
package package-from-compiler: sdk-source
	"$(NODE)" "$(ROOT)src/build/package.ts" "$(ROOT)" "$(WASM)" "$(BUILD)"

.PHONY: package-check
package-check: package
	SODS_PACKAGE_DIR="$(BUILD)" "$(NODE)" --test "$(ROOT)test/package/install.test.ts"

.PHONY: check-files-package
check-files-package: package
	SODS_PACKAGE_DIR="$(BUILD)" "$(NODE)" "$(ROOT)test/package/regular-file-execution.ts" "$(BUSYBOX_ELF)"

.PHONY: check-process-image-package
check-process-image-package: package
	SODS_PACKAGE_DIR="$(BUILD)" "$(NODE)" "$(ROOT)test/package/regular-file-execution.ts" "$(JQ_ELF)" static-image

.PHONY: stock-image-check
stock-image-check: build test-fixtures
	"$(NODE)" "$(ROOT)test/runtime/build-meter.mjs" "$(CARGO)" "$(BUILD)"
	SODS_WASM="$(WASM)" "$(NODE)" --test "$(ROOT)test/runtime/stock-image.test.mjs"

.PHONY: namespace-check
namespace-check: build test-fixtures
	SODS_WASM="$(WASM)" "$(NODE)" --test "$(ROOT)test/runtime/namespace-package.test.mjs"

.PHONY: shell-check
CHROMIUM ?= chromium
shell-check: package test-fixtures
	@test -n "$(GUEST)" || { echo "Set GUEST to the pinned Ricebox payload/guest directory"; exit 1; }
	SODS_WASM="$(WASM)" python3 "$(ROOT)test/package-profile.py" "$(GUEST)" --runtime-drivers --sods-wasm "$(WASM)" --chromium "$(CHROMIUM)"
	SODS_WASM="$(WASM)" SODS_PACKAGE_DIR="$(BUILD)" SODS_GUEST="$(GUEST)" CHROMIUM="$(CHROMIUM)" "$(NODE)" --test "$(ROOT)test/runtime/package-installed-shell.test.mjs"
	python3 "$(ROOT)test/package-native-retirement.py"

.PHONY: transport-check browser-check
transport-check: package test-fixtures
	SODS_WASM="$(WASM)" "$(NODE)" --test "$(ROOT)test/runtime/transport-replay.test.mjs"
	SODS_WASM="$(WASM)" SODS_PACKAGE_DIR="$(BUILD)" CHROMIUM="$(CHROMIUM)" "$(NODE)" --test "$(ROOT)test/runtime/transport-runtime.test.mjs"

browser-check: origin-test-fixture
	SODS_WASM="$(WASM)" CHROMIUM="$(CHROMIUM)" CATALOG_FIXTURES="$(ORIGIN_FIXTURES)" "$(NODE)" --test --test-concurrency=1 "$(ROOT)test/runtime/browser-worker.test.mjs" "$(ROOT)test/runtime/origin-worker.test.mjs"

.PHONY: cooperative-check
cooperative-check: package test-fixtures
	SODS_WASM="$(WASM)" SODS_PACKAGE_DIR="$(BUILD)" "$(NODE)" --test "$(ROOT)test/runtime/cooperative.test.mjs" "$(ROOT)test/runtime/cooperative-browser.test.mjs"

# Explicit offline distribution profile. The ordinary package above remains
# byte-identical and contains neither the opt-in module nor its compiler.
ACK_BUILD ?= $(BUILD)/acknowledged
ACK_RAW := $(ACK_BUILD)/wasm32-unknown-unknown/release/sods.wasm
ACK_WASM := $(ACK_BUILD)/sods.wasm
ACK_PACKAGE ?= $(ACK_BUILD)/package
.PHONY: package-acknowledged package-acknowledged-from-compiler package-acknowledged-check
package-acknowledged: build
package-acknowledged package-acknowledged-from-compiler: sdk-source
	RUSTFLAGS="-D warnings -C link-arg=--export-table -C link-arg=--growable-table -C link-arg=--export=sods_lengths" "$(CARGO)" build --manifest-path "$(ROOT)Cargo.toml" --frozen --offline --release --target wasm32-unknown-unknown --features acknowledged-output --target-dir "$(ACK_BUILD)"
	"$(NODE)" "$(ROOT)src/build/compiler.ts" "$(ACK_RAW)" "$(ACK_WASM)" "$(BUILD)/catalog-index.wasm"
	"$(NODE)" "$(ROOT)src/build/package.ts" "$(ROOT)" "$(WASM)" "$(ACK_PACKAGE)" "$(ACK_WASM)"
package-acknowledged-check: package-acknowledged
	SODS_ACK_PACKAGE="$(ACK_PACKAGE)/sods-0.0.1.tgz" SODS_WASM="$(WASM)" "$(NODE)" --test "$(ROOT)test/package/acknowledged.test.ts"
	# The installed package check compares its compiler against the build.
	cp "$(WASM)" "$(ACK_PACKAGE)/sods.wasm"
	SODS_PACKAGE_DIR="$(ACK_PACKAGE)" "$(NODE)" --test "$(ROOT)test/package/install.test.ts"
