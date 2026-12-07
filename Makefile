# SPDX-License-Identifier: MPL-2.0
#
# bnix entry points.
#
#   make image      build both image profiles (always rebuilds)
#   make test       cargo test, then boot the test image headless
#   make run        boot the dev image with a root shell on this terminal
#   make bump-base  move the base pin to the latest snapshot, show the diff
#   make clean      remove build/ and target/
#
# Everything generated lands in build/: the pinned mkosi checkout, its
# tools tree, caches and the images. Nothing is installed on the host.

# mkosi is pinned by tag and commit; the build refuses a tag that moved.
MKOSI_REPO := https://github.com/systemd/mkosi
MKOSI_TAG := v27.1
MKOSI_COMMIT := ecf7f5702bb2052b7a69cab3fe7d37bc3b9ad77b

BUILD := $(CURDIR)/build
MKOSI_DIR := $(BUILD)/tools/mkosi
MKOSI := $(MKOSI_DIR)/bin/mkosi
OUT := $(BUILD)/image

# The sysroot of the toolchain in rust-toolchain.toml; rustup's proxy picks
# it from that file. The image build mounts it as its Rust toolchain.
RUST_SYSROOT = $(shell cd '$(CURDIR)' && rustc --print sysroot)

MKOSI_ARGS = \
  --directory='$(CURDIR)/image' \
  --output-directory='$(OUT)' \
  --cache-directory='$(BUILD)/cache' \
  --package-cache-dir='$(BUILD)/cache/packages' \
  --build-directory='$(BUILD)/mkosi-build' \
  --build-sources='$(RUST_SYSROOT):rust'

# Inputs of the image; `run` and `test` rebuild only when one changed.
IMAGE_INPUTS := $(shell find image tests/bootcheck -type f) \
  Cargo.toml Cargo.lock rust-toolchain.toml

PROFILES := test dev

# mkosi builds share one cache and tools tree: never run two at once.
.NOTPARALLEL:

.PHONY: image run test bump-base clean toolchain

image: toolchain $(MKOSI)
	@for p in $(PROFILES); do \
	  $(MKOSI) $(MKOSI_ARGS) --profile=$$p --force build || exit 1; \
	done

$(OUT)/bnix-%.raw: $(IMAGE_INPUTS) | toolchain $(MKOSI)
	$(MKOSI) $(MKOSI_ARGS) --profile=$* --force build

test: $(OUT)/bnix-test.raw
	cargo test --workspace
	tests/boot/run.sh --test '$(OUT)/bnix-test.raw'

run: $(OUT)/bnix-dev.raw
	tests/boot/run.sh --interactive '$(OUT)/bnix-dev.raw'

bump-base: toolchain $(MKOSI)
	image/bump-base.sh '$(MKOSI)' $(MKOSI_ARGS)

# Install the pinned toolchain if rustup doesn't have it yet.
toolchain:
	@cd '$(CURDIR)' && rustup toolchain install >/dev/null

$(MKOSI):
	rm -rf '$(MKOSI_DIR)'
	git -c advice.detachedHead=false clone -q --depth 1 \
	  --branch '$(MKOSI_TAG)' '$(MKOSI_REPO)' '$(MKOSI_DIR)'
	@test "$$(git -C '$(MKOSI_DIR)' rev-parse HEAD)" = '$(MKOSI_COMMIT)' || \
	  { echo "mkosi $(MKOSI_TAG) is not commit $(MKOSI_COMMIT)" >&2; \
	    rm -rf '$(MKOSI_DIR)'; exit 1; }

# mkosi leaves some read-only directories behind; make them writable first.
clean:
	@if [ -d '$(BUILD)' ]; then chmod -R u+rwX '$(BUILD)'; fi
	rm -rf '$(BUILD)'
	cargo clean
