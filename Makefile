# HarnessOS — build entrypoint.
#
# Linux host with toolchain:   make _build && make smoke
# macOS / other host:          make bootstrap && make docker-build && make docker-smoke
#
# All image work (kernel, rootfs, ext4, QEMU) runs inside the Docker build image.

BUILD_IMAGE ?= harnessos-build
# The image is x86-64 regardless of the host; on Apple Silicon Docker emulates it.
PLATFORM    ?= linux/amd64
# static glibc so the harness binaries run in the busybox rootfs
# Static glibc intentionally emits getaddrinfo/dlopen warnings at link time;
# HarnessOS ships the matching glibc runtime libraries. Keep these builds quiet
# without disabling real linker diagnostics.
STATIC_RUSTFLAGS ?= -C target-feature=+crt-static -A linker_messages
# crt-static must NOT reach host artifacts (proc-macros): recent cargo rejects
# "cannot produce proc-macro ... target does not support these crate types".
# Build with an explicit --target and put the static flags in
# CARGO_TARGET_<TRIPLE>_RUSTFLAGS (target-only); CARGO_BUILD_RUSTFLAGS keeps the
# host (proc-macro/build-script) side dynamic. Same pattern as arm64/build-rust.sh.
STATIC_TARGET   ?= x86_64-unknown-linux-gnu
HOST_RUSTFLAGS  ?= -A linker_messages
# Downstream scripts (build-rootfs.sh, tests/*) read target/release/...;
# with --target cargo writes target/$(STATIC_TARGET)/release instead.
RELEASE_LINK    := target/release
# `docker run` does not inherit the host environment; the wrapper forwards
# GUEST_TIMEOUT_SCALE (set by CI for the x86 TCG guests) into the container
# and is a plain `docker` pass-through when the variable is absent.
DOCKER      ?= ./scripts/docker-guest.sh
DOCKER_RUN  := $(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE)

.PHONY: help bootstrap shell console arm64-build-image arm64-kernel arm64-userland arm64-llama arm64-rust arm64-initramfs arm64-stage1 arm64-hvf-bench arm64-shell arm64-rootfs arm64-boot arm64-slots arm64-disk arm64-console arm64-console-test arm64-smoke arm64-model arm64-stage2 arm64-rollback-test arm64-luks-test arm64-ci arm64-gates arm64-installer arm64-installer-iso arm64-installer-media model-iso arm64-installer-test arm64-installer-media-test arm64-installer-tui-test arm64-sbom arm64-release arm64-release-test docker-build docker-run docker-smoke docker-sbom docker-slots boot docker-rollback-test docker-ab-deploy docker-rollback docker-sandbox docker-soak docker-soak-guest docker-chaos docker-fuzz release release-test docker-release docker-release-test acceptance soak-guest chaos fuzz disk ab-rollback _build binaries tools llama model kernel rootfs image run smoke validate i18n-check test fmt lint clean distclean slots state ab-deploy rollback sbom soak

help:
	@echo "HarnessOS targets:"
	@echo "  make validate      - validate harness.toml and tool manifests"
	@echo "  make test          - cargo test --workspace"
	@echo "  make fmt           - cargo fmt --all"
	@echo "  make lint          - fmt check + clippy (deny warnings)"
	@echo "  make bootstrap     - build the Docker build image"
	@echo "  make docker-build  - build kernel+rootfs+image inside Docker"
	@echo "  make console       - interactive console (REBUILD=1 rebuilds the image first)"
	@echo "  make docker-run    - interactive QEMU console inside Docker"
	@echo "  make docker-smoke  - QEMU smoke test inside Docker"
	@echo "  make binaries      - build static Rust harness binaries (crt-static)"
	@echo "  make tools         - build static tool binaries (fs.read, fs.write, calc)"
	@echo "  make llama         - build llama.cpp llama-server"
	@echo "  make model         - build the model layer (models.img, MODEL=...)"
	@echo "  make model-iso     - build data ISO with the bundled Qwen3 GGUF (USB/CD)"
	@echo "  make arm64-stage1  - ARM64 build env, kernel, userland, llama.cpp, initramfs"
	@echo "  make arm64-hvf-bench - boot ARM64 kernel+initramfs under HVF and run llama-bench"
	@echo "  make arm64-shell   - interactive ARM64 busybox shell under HVF (dev, not the OS console)"
	@echo "  make arm64-stage2  - ARM64 rootfs + UEFI disk + smoke (stage 2)"
	@echo "  make arm64-console - boot the ARM64 OS console (HVF)"
	@echo "  make arm64-rollback-test - A/B rollback gate on ARM64"
	@echo "  make arm64-luks-test - LUKS2 state unlock gate on ARM64"
	@echo "  make arm64-ci / arm64-gates - local CI: smoke+console / agent gates"
	@echo "  make arm64-installer-iso - ARM64 installer ISO (AUTO=1 unattended)"
	@echo "  make arm64-installer-media - ARM64 USB installer image"
	@echo "  make arm64-installer-test - install ISO -> boot target gate"
	@echo "  make arm64-release      - ARM64 beta bundle (dist/, SBOM, checksums)"
	@echo "  make arm64-release-test - verify bundle + SMOKE boot"
	@echo "  make state         - build the shared state layer (state.img)"
	@echo "  make slots         - build A/B root slots (a and b)"
	@echo "  make ab-deploy     - deploy slot SLOT=b with health check + rollback"
	@echo "  make rollback      - switch back to the previous slot"
	@echo "  make sbom          - SBOM and SHA256SUMS for the artifacts"
	@echo "  make disk          - build UEFI GPT disk (ESP + slots A/B + state)"
	@echo "  make release       - assemble dist/harnessos-<version>.tar.gz"
	@echo "  make soak          - short stability soak (ITER=200)"
	@echo "  make acceptance    - full clean-checkout acceptance (Docker)"
	@echo "  make chaos         - chaos scenarios in the guest (kill -9, disk full, power loss)"
	@echo "  make soak-guest    - tool-call soak inside the guest (ITER=200)"
	@echo "  make fuzz          - random-input fuzzing of parsers (ITER=2000)"
	@echo "  make ab-rollback   - UEFI auto-rollback test (health commit, 2 failed boots, power loss)"
	@echo "  make http-fetch-test - http.fetch allowlist integration test"
	@echo "  make http-fetch-spill-test - http.fetch large response and spill integration test"
	@echo "  make http-download-test - http.download streaming/quota/SHA integration test"
	@echo "  make git-fetch-test - git.fetch snapshot/archive safety integration test"
	@echo "  make webgw-test    - webgw Unix-socket search provider integration test"
	@echo "  make network-tools-test - QEMU network tools and webgw end-to-end gate"
	@echo "  make local-model-settings-test - QEMU local llama settings, reload and thinking gate"
	@echo "  make grammar-test  - GBNF grammar integration test (valid ReAct JSON)"
	@echo "  make tls-test      - http.fetch TLS policy test (CA/hostname verification)"
	@echo "  make remote-test   - SSH remote management test (key-only, hostfwd)"
	@echo "  make cloud-llm-test - local/cloud LLM gateway switching test"
	@echo "  make _build        - build binaries+kernel+rootfs+image on this host"
	@echo "  make kernel        - build the Linux kernel"
	@echo "  make rootfs        - build the minimal rootfs"
	@echo "  make image         - build the ext4 image"
	@echo "  make run           - boot the image in QEMU (interactive)"
	@echo "  make smoke         - boot, assert HARNESSOS_READY, power off"
	@echo "  make clean         - remove build artifacts"
	@echo "  make distclean     - also remove target/"

i18n-check:
	python3 scripts/check-i18n.py

validate:
	python3 scripts/validate-config.py

check-vendors:
	bash tests/meta/no_vendor_profiles.sh

test:
	cargo test --workspace

# Lightweight GenAI semconv conformance gate (no OS boot required).
otel-semconv-check:
	python3 tests/otel/semconv_check.py tests/otel/fixtures/sample_spans.json

# Non-blocking Weaver live-check report (never fails the build).
weaver-live-check:
	bash tests/otel/weaver_live_check.sh

fmt:
	cargo fmt --all

lint:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings

bootstrap:
	$(DOCKER) build --platform $(PLATFORM) -t $(BUILD_IMAGE) -f Dockerfile.build .

shell:
	$(DOCKER_RUN) bash

docker-build:
	$(DOCKER_RUN) make -f Makefile _build

console:
	REBUILD=$(REBUILD) ./scripts/console.sh

.PHONY: ui-i18n-test ui-widget-test ui-ui-approval-test docker-agent-sandbox-test ui-chat-concurrency-test docker-ui-chat-concurrency-test spill-test docker-spill-test fs-tools-test docker-fs-tools-test patch-test docker-patch-test errors-test docker-errors-test mcp-test docker-mcp-test mcp-grants-test docker-mcp-grants-test tool-scopes-test docker-tool-scopes-test memory-test docker-memory-test observation-test docker-observation-test otlp-test docker-otlp-test pkg-test docker-pkg-test pkg-install-test docker-pkg-install-test skill-test docker-skill-test goal-test docker-goal-test team-test docker-team-test schedule-test docker-schedule-test storage-test docker-storage-test audit-test docker-audit-test agent-audit-test docker-agent-audit-test app-manager-test docker-app-manager-test app-manager-prompt-test docker-app-manager-prompt-test security-test docker-security-test security-freeze-test docker-security-freeze-test security-revoke-test docker-security-revoke-test system-agent-test docker-system-agent-test system-supervisor-test docker-system-supervisor-test stored-agent-test docker-stored-agent-test logd-agent-test docker-logd-agent-test guardd-agent-test docker-guardd-agent-test updated-agent-test docker-updated-agent-test netd-agent-test docker-netd-agent-test system-status-test docker-system-status-test system-fault-test docker-system-fault-test system-restart-test docker-system-restart-test ota-test docker-ota-test ota-apply-test docker-ota-apply-test ota-downgrade-test docker-ota-downgrade-test ota-rotation-test docker-ota-rotation-test ota-uefi-counter-test docker-ota-uefi-counter-test update-test docker-update-test
docker-agent-sandbox-test:
	$(DOCKER_RUN) python3 tests/agent/sandbox.py

docker-run: docker-build
	$(DOCKER) run --rm -it --platform $(PLATFORM) -p 127.0.0.1:2222:2222 -p 127.0.0.1:8090:8090 -e SLOT=$(SLOT) -e UI_PORT=8090 -e HOSTFWD_ADDR=0.0.0.0 -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) make -f Makefile run

docker-smoke:
	$(DOCKER) run --rm --platform $(PLATFORM) -e SLOT=$(SLOT) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) make -f Makefile smoke

docker-sbom:
	$(DOCKER_RUN) ./image/build/sbom.sh

docker-slots:
	$(DOCKER_RUN) make -f Makefile slots

docker-rollback-test:
	$(DOCKER_RUN) ./scripts/ci-rollback-test.sh

docker-ab-deploy:
	$(DOCKER) run --rm --platform $(PLATFORM) -e SLOT=$(SLOT) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./scripts/ab-deploy.sh $(SLOT)

docker-rollback:
	$(DOCKER_RUN) ./scripts/ab-deploy.sh --rollback

docker-sandbox:
	$(DOCKER) run --rm --platform $(PLATFORM) --security-opt seccomp=unconfined -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/sandbox/sandbox.sh

docker-soak:
	$(DOCKER) run --rm --platform $(PLATFORM) -e ITER=$(ITER) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) make -f Makefile soak

_build: binaries tools boot llama kernel rootfs image model

binaries:
	@if [ "$${SKIP_BINARIES:-0}" = "1" ]; then \
		echo "binaries: skipped (SKIP_BINARIES=1)"; \
	else \
		CARGO_BUILD_RUSTFLAGS="$(HOST_RUSTFLAGS)" \
		CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="$(STATIC_RUSTFLAGS)" \
		cargo build --release --target $(STATIC_TARGET) --workspace && \
		{ [ -L $(RELEASE_LINK) ] || { rm -rf $(RELEASE_LINK) && ln -s $(STATIC_TARGET)/release $(RELEASE_LINK); }; } && \
		echo "binaries: built (static)"; \
	fi

tools:
	@if [ "$${SKIP_BINARIES:-0}" = "1" ]; then \
		echo "tools: skipped (SKIP_BINARIES=1)"; \
	else \
		for crate in tools/example-fs-read tools/fs-write tools/fs-edit tools/calc tools/http-fetch tools/http-download tools/git-fetch tools/net-ping tools/mcp-demo; do \
			CARGO_BUILD_RUSTFLAGS="$(HOST_RUSTFLAGS)" \
			CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="$(STATIC_RUSTFLAGS)" \
			cargo build --release --target $(STATIC_TARGET) \
				--manifest-path "$$crate/Cargo.toml" || exit 1; \
			[ -L "$$crate/target/release" ] \
				|| { rm -rf "$$crate/target/release" \
					&& ln -s $(STATIC_TARGET)/release "$$crate/target/release"; } || exit 1; \
		done; \
		echo "tools: built (static)"; \
	fi

# UEFI boot manager (needs x86_64-unknown-uefi target; installed in Dockerfile.build).
boot:
	./image/build/build-boot.sh

llama:
	./image/build/build-llama.sh

model:
	./image/build/build-model.sh

# --- ARM64 (stage 0-1: toolchain and build) -------------------------------
# Native arm64 build image (no Rosetta). On an x86_64 host use the cross
# toolchain in Dockerfile.build instead.
ARM64_BUILD_IMAGE ?= harnessos-build-arm64
ARM64_DOCKER := $(DOCKER) run --rm --platform linux/arm64 -v "$(CURDIR):/work" -w /work $(ARM64_BUILD_IMAGE)

arm64-build-image:
	$(DOCKER) build --platform linux/arm64 -t $(ARM64_BUILD_IMAGE) -f Dockerfile.build.arm64 .

arm64-kernel:
	$(ARM64_DOCKER) ./image/build/arm64/build-kernel.sh

arm64-userland:
	$(ARM64_DOCKER) ./image/build/arm64/build-userland.sh

arm64-llama:
	$(ARM64_DOCKER) ./image/build/arm64/build-llama.sh

arm64-rust:
	$(ARM64_DOCKER) ./image/build/arm64/build-rust.sh

arm64-initramfs:
	$(ARM64_DOCKER) ./image/build/arm64/build-initramfs.sh

arm64-stage1: arm64-build-image
	$(ARM64_DOCKER) sh -c './image/build/arm64/build-kernel.sh && \
		./image/build/arm64/build-userland.sh && \
		./image/build/arm64/build-llama.sh && \
		./image/build/arm64/build-rust.sh && \
		./image/build/arm64/build-initramfs.sh'

arm64-hvf-bench:
	$(ARM64_DOCKER) ./image/build/arm64/build-initramfs.sh
	./image/build/arm64/hvf-bench.sh

arm64-shell:
	$(ARM64_DOCKER) env SHELL=1 ./image/build/arm64/build-initramfs.sh
	./image/build/arm64/shell.sh

arm64-rootfs:
	$(ARM64_DOCKER) ./image/build/arm64/build-rootfs.sh

arm64-boot:
	$(ARM64_DOCKER) ./image/build/arm64/build-boot.sh

arm64-slots:
	$(ARM64_DOCKER) ./image/build/arm64/build-slots.sh

arm64-disk:
	$(ARM64_DOCKER) ./image/build/arm64/build-disk.sh

arm64-console:
	./image/build/arm64/console.sh

arm64-console-test:
	python3 tests/arm64/console_check.py

arm64-smoke:
	./image/build/arm64/smoke.sh

# Model layer for ARM64 (same pinned GGUFs as x86_64, written to out-arm64).
arm64-model:
	$(ARM64_DOCKER) env OUT_DIR=/work/image/out-arm64 ./image/build/build-model.sh

arm64-stage2: arm64-boot arm64-model
	$(ARM64_DOCKER) ./image/build/arm64/build-slots.sh
	@# Docker steps run as root; smoke.sh runs on the host and needs write access.
	@if [ "$$(id -u)" != "0" ] && [ "$$(uname)" != "Darwin" ]; then \
		sudo chown -R "$$(id -u):$$(id -g)" image/out-arm64; \
	fi
	./image/build/arm64/smoke.sh

arm64-ci: arm64-stage2
	./image/build/arm64/smoke.sh
	python3 tests/arm64/console_check.py

arm64-gates:
	./tests/arm64/gates.sh

arm64-installer:
	$(ARM64_DOCKER) ./image/build/arm64/build-installer.sh

model-iso:
	./image/build/build-model-iso.sh

arm64-installer-iso: arm64-installer
	$(ARM64_DOCKER) env AUTO=$(AUTO) ./image/build/arm64/build-installer-iso.sh

arm64-installer-media: arm64-installer-iso
	$(ARM64_DOCKER) ./image/build/arm64/build-installer-media.sh

arm64-installer-test:
	$(ARM64_DOCKER) env AUTO=1 ISO_PATH=/work/image/out-arm64/installer-arm64-auto.iso ./image/build/arm64/build-installer-iso.sh
	ISO_PATH=image/out-arm64/installer-arm64-auto.iso ./tests/install/iso_arm64.sh
	rm -f image/out-arm64/installer-arm64-auto.iso

arm64-install-models-test: arm64-installer
	$(ARM64_DOCKER) env INSTALL=/work/build/arm64-installer/aarch64-unknown-linux-gnu/release/harness-install ARTIFACTS=/work/image/out-arm64 ./tests/install/models.sh

arm64-install-phase3-test: arm64-installer
	$(ARM64_DOCKER) env INSTALL=/work/build/arm64-installer/aarch64-unknown-linux-gnu/release/harness-install ARTIFACTS=/work/image/out-arm64 ./tests/install/phase3.sh

arm64-install-firstboot-test: arm64-installer
	./tests/install/firstboot_arm64.py

arm64-install-rollback-test: arm64-installer
	./tests/install/rollback_arm64.py

arm64-install-degraded-test: arm64-installer
	./tests/install/degraded_arm64.py

arm64-install-luks-test: arm64-installer
	./tests/install/luks_arm64.py

arm64-installer-media-test:
	./tests/install/media_arm64.sh

arm64-installer-tui-test:
	./tests/install/tui_arm64.sh

arm64-sbom:
	$(ARM64_DOCKER) ./image/build/arm64/sbom.sh

arm64-release: arm64-sbom
	./image/build/arm64/make-release.sh

arm64-release-test: arm64-release
	./tests/release/arm64_release.sh

arm64-luks-test:
	$(DOCKER) run --rm --privileged --platform linux/arm64 -v "$(CURDIR):/work" -w /work \
		harnessos-build-arm64 sh -c 'OUT_DIR=/work/image/out-arm64 ./image/build/build-state-encrypted.sh'
	$(ARM64_DOCKER) sh -c 'STATE_LUKS=1 ./image/build/arm64/build-disk.sh'
	REQUIRE_LUKS=1 ./image/build/arm64/smoke.sh; rc=$$?; \
		$(ARM64_DOCKER) ./image/build/arm64/build-disk.sh; exit $$rc

arm64-rollback-test:
	BROKEN_SLOT_B=1 $(ARM64_DOCKER) ./image/build/arm64/build-slots.sh
	./image/build/arm64/rollback-test.sh; rc=$$?; \
		$(ARM64_DOCKER) ./image/build/arm64/build-slots.sh; exit $$rc

kernel:
	./image/build/build-kernel.sh

rootfs: binaries tools llama
	./image/build/build-rootfs.sh

image: rootfs
	./image/build/mkimage.sh

run:
	@SLOT=$(SLOT) ./image/build/run-qemu.sh

smoke:
	SLOT=$(SLOT) ./image/build/smoke.sh

state:
	./image/build/build-state.sh

slots:
	./image/build/build-slots.sh

ab-deploy:
	SLOT=$(SLOT) ./scripts/ab-deploy.sh $(SLOT)

rollback:
	./scripts/ab-deploy.sh --rollback

sbom:
	./image/build/sbom.sh

disk:
	./image/build/build-disk.sh

release: sbom
	./image/build/make-release.sh

release-test: release
	./tests/release/x86_release.sh

docker-release:
	$(DOCKER_RUN) make -f Makefile release

docker-release-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) bash -lc 'set -euo pipefail; ./tests/release/trust_separation.sh; make -f Makefile sbom >/dev/null; h1=$$(sha256sum image/out/sbom.json image/out/SHA256SUMS); make -f Makefile sbom >/dev/null; h2=$$(sha256sum image/out/sbom.json image/out/SHA256SUMS); [ "$$h1" = "$$h2" ] || { echo "release: SBOM is not reproducible" >&2; exit 1; }; openssl genpkey -algorithm Ed25519 -out /tmp/release.pem; openssl pkey -in /tmp/release.pem -pubout -out /tmp/release.pub; SIGNING_KEY=/tmp/release.pem make -f Makefile release; h3=$$(sha256sum dist/harnessos-*.tar.gz dist/harnessos-*.tar.gz.sig); SIGNING_KEY=/tmp/release.pem make -f Makefile release >/dev/null; h4=$$(sha256sum dist/harnessos-*.tar.gz dist/harnessos-*.tar.gz.sig); [ "$$h3" = "$$h4" ] || { echo "release: tarball/signature is not reproducible" >&2; exit 1; }; RELEASE_PUBKEY=/tmp/release.pub ./tests/release/x86_release.sh' 

acceptance:
	$(DOCKER_RUN) ./scripts/acceptance.sh

chaos:
	./tests/chaos/chaos.py

soak-guest:
	ITER=$(ITER) ./tests/soak/soak_guest.py

fuzz:
	ITER=$(ITER) ./tests/fuzz/fuzz.sh

docker-chaos:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/chaos/chaos.py

docker-soak-guest:
	$(DOCKER) run --rm --platform $(PLATFORM) -e ITER=$(ITER) -e SLOT=$(SLOT) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/soak/soak_guest.py

docker-fuzz:
	$(DOCKER) run --rm --platform $(PLATFORM) -e ITER=$(ITER) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/fuzz/fuzz.sh

ab-rollback:
	./tests/ab/rollback.py

docker-ab-rollback:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/ab/rollback.py

http-fetch-test:
	./tests/http-fetch/test.sh

docker-http-fetch-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/http-fetch/test.sh

http-fetch-spill-test:
	./tests/http-fetch/spill-test.sh

docker-http-fetch-spill-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/http-fetch/spill-test.sh

http-download-test:
	./tests/http-download/test.sh

docker-http-download-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/http-download/test.sh

git-fetch-test:
	./tests/git-fetch/test.sh

docker-git-fetch-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/git-fetch/test.sh

webgw-test:
	./tests/webgw/test.sh

docker-webgw-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/webgw/test.sh

network-tools-test:
	./tests/agent/network_tools.py

docker-network-tools-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) python3 tests/agent/network_tools.py

grammar-test:
	./tests/grammar/test.sh

docker-grammar-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/grammar/test.sh

tls-test:
	./tests/http-fetch/tls-test.sh

docker-tls-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/http-fetch/tls-test.sh

remote-test:
	./tests/remote/test.py

cloud-llm-test:
	./tests/cloud-llm/test.sh

http-proxy-test:
	./tests/http-fetch/proxy-test.sh

docker-cloud-llm-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/cloud-llm/test.sh

docker-http-proxy-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/http-fetch/proxy-test.sh

.PHONY: installer install-test installer-tui-selftest framebuffer-test docker-installer-tui-selftest

installer:
	CARGO_BUILD_RUSTFLAGS="$(HOST_RUSTFLAGS)" \
	CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="$(STATIC_RUSTFLAGS)" \
	cargo build --release --target $(STATIC_TARGET) -p harnessos-installer
	[ -L $(RELEASE_LINK) ] || { rm -rf $(RELEASE_LINK) && ln -s $(STATIC_TARGET)/release $(RELEASE_LINK); }

install-test: installer
	./tests/install/test.sh

installer-tui-selftest:
	./installer/tui.sh --self-test

framebuffer-test:
	./tests/install/framebuffer.sh

docker-installer-tui-selftest:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./installer/tui.sh --self-test

docker-framebuffer-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/install/framebuffer.sh

docker-install-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/install/test.sh

install-phase3-test: installer
	./tests/install/phase3.sh

install-models-test: installer
	./tests/install/models.sh

docker-install-models-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/install/models.sh

docker-install-phase3-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/install/phase3.sh

install-firstboot-test: installer
	./tests/install/firstboot.py

docker-install-firstboot-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/install/firstboot.py

headless-test:
	./tests/agent/headless.py

fs-edit-test:
	./tests/agent/fs_edit.py

spill-test:
	./tests/agent/spill.py

docker-spill-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/spill.py

fs-tools-test:
	./tests/agent/fs_tools.py

docker-fs-tools-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/fs_tools.py

patch-test:
	./tests/agent/patch.py

docker-patch-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/patch.py

errors-test:
	./tests/agent/errors.py

docker-errors-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/errors.py

mcp-test:
	./tests/agent/mcp.py

docker-mcp-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/mcp.py

mcp-grants-test:
	./tests/agent/mcp_grants.py

docker-mcp-grants-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/mcp_grants.py

tool-scopes-test:
	./tests/agent/tool_scopes.py

docker-tool-scopes-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/tool_scopes.py

memory-test:
	./tests/agent/memory.py

docker-memory-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/memory.py

observation-test:
	./tests/agent/observation.py

docker-observation-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/observation.py

otlp-test:
	./tests/agent/otlp.py

docker-otlp-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/otlp.py

pkg-test:
	./tests/agent/pkg.py

docker-pkg-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/pkg.py

pkg-install-test:
	./tests/agent/pkg_install.py

docker-pkg-install-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/pkg_install.py

packages-test:
	./tests/agent/packages.py

docker-packages-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/packages.py

skill-test:
	./tests/agent/skill.py

docker-skill-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/skill.py

goal-test:
	./tests/agent/goal.py

docker-goal-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/goal.py

team-test:
	./tests/agent/team.py

docker-team-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/team.py

schedule-test:
	./tests/agent/schedule.py

docker-schedule-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/schedule.py

storage-test:
	./tests/agent/storage.py

docker-storage-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/storage.py

audit-test:
	./tests/agent/audit.py

docker-audit-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/audit.py

agent-audit-test:
	./tests/agent/agent_audit.py

docker-agent-audit-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/agent_audit.py

security-test:
	./tests/agent/security.py

docker-security-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/security.py

security-freeze-test:
	./tests/agent/security_freeze.py

docker-security-freeze-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/security_freeze.py

security-revoke-test:
	./tests/agent/security_revoke.py

docker-security-revoke-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/security_revoke.py

system-agent-test:
	./tests/agent/system_agent.py

docker-system-agent-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/system_agent.py

system-supervisor-test:
	./tests/agent/system_supervisor.py

docker-system-supervisor-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/system_supervisor.py

stored-agent-test:
	./tests/agent/stored_agent.py

docker-stored-agent-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/stored_agent.py

logd-agent-test:
	./tests/agent/logd_agent.py

docker-logd-agent-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/logd_agent.py

guardd-agent-test:
	./tests/agent/guardd_agent.py

docker-guardd-agent-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/guardd_agent.py

updated-agent-test:
	./tests/agent/updated_agent.py

docker-updated-agent-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/updated_agent.py

netd-agent-test:
	./tests/agent/netd_agent.py

docker-netd-agent-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/netd_agent.py

system-status-test:
	./tests/agent/system_status.py

docker-system-status-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/system_status.py

system-fault-test:
	./tests/agent/system_fault.py

docker-system-fault-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/system_fault.py

system-restart-test:
	./tests/agent/system_restart.py

docker-system-restart-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/system_restart.py

system-roles-fault-test:
	./tests/agent/system_roles_fault.py

docker-system-roles-fault-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/system_roles_fault.py

ota-test:
	./tests/agent/ota.py

docker-ota-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/ota.py

ota-apply-test:
	./tests/agent/ota_apply.py

docker-ota-apply-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/ota_apply.py

ota-downgrade-test:
	./tests/agent/ota_downgrade.py

docker-ota-downgrade-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/ota_downgrade.py

ota-rotation-test:
	./tests/agent/ota_rotation.py

docker-ota-rotation-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/ota_rotation.py

ota-uefi-counter-test:
	./tests/agent/ota_uefi_counter.py

docker-ota-uefi-counter-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/ota_uefi_counter.py


update-test:
	./tests/agent/update.py

docker-update-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/update.py

checkpoint-test:
	./tests/agent/checkpoint.py

bash-test:
	./tests/agent/bash.py

jobs-test:
	./tests/agent/jobs.py

persistent-test:
	./tests/agent/persistent.py

docker-persistent-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/persistent.py

docker-jobs-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/jobs.py

docker-bash-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/bash.py

docker-checkpoint-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/checkpoint.py

docker-fs-edit-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/fs_edit.py

docker-headless-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/headless.py

pty-test:
	./tests/agent/pty.py

docker-pty-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/pty.py

userland-test:
	./tests/install/userland.sh

docker-userland-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/install/userland.sh

glob-grep-test:
	./tests/agent/glob_grep.py

docker-glob-grep-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/glob_grep.py

session-resume-test:
	./tests/agent/session_resume.py

docker-session-resume-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/session_resume.py

model-scope-test:
	./tests/agent/model_scope.py

docker-model-scope-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/model_scope.py

model-switch-test:
	./tests/agent/model_switch.py

docker-model-switch-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/model_switch.py

local-model-settings-test:
	./tests/agent/local_model_settings.py

docker-local-model-settings-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/local_model_settings.py

registry-test:
	./tests/agent/registry.py

docker-registry-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/registry.py

worker-test:
	./tests/agent/worker.py

docker-worker-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/worker.py

orchestrator-test:
	./tests/agent/orchestrator.py

install-use-test:
	./tests/agent/install_use.py

ui-p1-test:
	./tests/agent/ui_p1.py

ui-i18n-test:
	./tests/ui/run_i18n.sh

ui-a2ui-test:
	./tests/ui/run_a2ui.sh

ui-desktop-test:
	./tests/ui/run_desktop.sh

ui-app-builder-test:
	./tests/ui/run_app_builder.sh

ui-widget-test:
	./tests/ui/run_widget.sh

ui-ui-approval-test:
	./tests/ui/run_ui_approval.sh

ui-boot-test:
	./tests/ui/run_boot.sh

ui-model-scope-test:
	./tests/ui/run_model_scope.sh

ui-stage4-test:
	./tests/ui/run_stage4.sh

arm64-ui-api-test:
	./tests/arm64/run_gate.sh tests/release/ui_api.py

docker-ui-api-test:
	$(DOCKER_RUN) python3 tests/release/ui_api.py

ui-chat-concurrency-test:
	./tests/agent/ui_chat_concurrency.py

trace-test:
	./tests/agent/trace.py

oci-test:
	./tests/agent/oci.py

docker-oci-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/oci.py

docker-trace-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/trace.py

ui-p1-check:
	./tests/ui/run_p1.sh

docker-ui-p1-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/ui_p1.py

docker-ui-chat-concurrency-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/ui_chat_concurrency.py

docker-install-use-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/install_use.py

docker-orchestrator-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/orchestrator.py

agent-cli-test:
	$(DOCKER_RUN) ./tests/agent/agent_cli.py

docker-agent-cli-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/agent_cli.py


app-manager-test:
	./tests/agent/app_manager.py

docker-app-manager-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/app_manager.py

app-manager-prompt-test:
	./tests/agent/app_manager_prompt.py

docker-app-manager-prompt-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/app_manager_prompt.py

agent-forge-test:
	$(DOCKER_RUN) ./tests/agent/agent_forge.py

docker-agent-forge-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/agent/agent_forge.py

installer-media:
	./image/build/build-installer-media.sh

installer-release: installer-media
	./image/build/make-installer-release.sh

installer-iso:
	./image/build/build-installer-iso.sh

installer-iso-test: installer-iso
	AUTO=1 ISO_PATH=image/out/installer-auto.iso ./image/build/build-installer-iso.sh
	./tests/install/iso.sh

installer-iso-release: installer-iso
	./image/build/make-installer-iso-release.sh

docker-installer-iso-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) bash -c 'AUTO=1 ISO_PATH=image/out/installer-auto.iso ./image/build/build-installer-iso.sh && ./tests/install/iso.sh' 

installer-media-test: installer-media
	./tests/install/media.sh

docker-installer-media-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/install/media.sh

docker-installer-media:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./image/build/build-installer-media.sh

vbox-image:
	./image/build/build-vbox-image.sh

vbox-smoke: vbox-image
	./tests/vbox/smoke.sh

vbox-release: vbox-image
	./image/build/make-vbox-release.sh

docker-vbox-smoke:
	$(DOCKER) run --rm --platform $(PLATFORM) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/vbox/smoke.sh

encrypted-state:
	./image/build/build-state-encrypted.sh

encrypted-disk: encrypted-state
	./image/build/build-disk-encrypted.sh

encrypted-smoke: encrypted-disk
	./image/build/smoke-encrypted.sh

sign:
	./scripts/sign-release.sh

verify-signatures:
	@for f in dist/*.tar.gz; do [ -f "$$f.sig" ] || continue; \
		./scripts/verify-release-signature.sh "$$f" "$${RELEASE_PUBKEY:?set RELEASE_PUBKEY}"; done

docker-remote-test:
	$(DOCKER) run --rm --platform $(PLATFORM) -e SSH_PORT=$(SSH_PORT) -v "$(CURDIR):/work" -w /work $(BUILD_IMAGE) ./tests/remote/test.py

soak:
	ITER=$(ITER) ./tests/soak/soak.sh

clean:
	rm -rf build image/out

distclean: clean
	rm -rf target

.PHONY: ui-desktop-test

.PHONY: ui-boot-test
.PHONY: ui-model-scope-test
