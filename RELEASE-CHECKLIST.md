# HarnessOS release checklist (Stage 2 M5)

Use this checklist for every x86_64/ARM64 release. All release artifacts must be
built from a clean checkout with production trust roots and a release signing
key that is stored outside the repository.

## Inputs

- `SIGNING_KEY=<ed25519 private key PEM>` — release signing key (never committed).
- `RELEASE_PUBKEY=<ed25519 public key PEM>` — published separately for verification.
- `HARNESSOS_PRODUCTION=1` — production build; the release script rejects dev trust roots.
- `HARNESSOS_TRUST_DIR=/work/image/trust/prod` — directory with production
  `agent.pub`, `tool.pub`, `runtime.pub` (and optional `update.pub` /
  `update-next.pub`). It must differ from `image/agents/*.pub`.
- `HARNESSOS_AGENT_SIGNING_SEED=<32-byte-hex>` — private agent signing seed
  matching production `agent.pub`; used only during the image build to re-sign
  the built-in worker-coder/assistant/app-manager manifests. Never put it in
  the image, SBOM, repo, or logs.
- `SOURCE_DATE_EPOCH=<unix seconds>` — fixed timestamp for reproducible SBOM/tar.

## 1. Production trust roots

```sh
./scripts/check-production-trust.sh image/trust/prod
```

The check rejects the development keys in `image/agents`, malformed keys and
any private/seed material in the trust directory.

## 2. Build and release — x86_64 (inside `harnessos-build`)

```sh
docker run --rm --platform linux/amd64 \
  -v "$PWD:/work" -w /work \
  -e HARNESSOS_PRODUCTION=1 \
  -e HARNESSOS_TRUST_DIR=/work/image/trust/prod \
  -e HARNESSOS_AGENT_SIGNING_SEED="$HARNESSOS_AGENT_SIGNING_SEED" \
  harnessos-build bash -lc '
    set -euo pipefail
    make -f Makefile _build          # rootfs/disk with production trust roots
    make -f Makefile sbom
    SIGNING_KEY=/tmp/release.pem make -f Makefile release
    ./tests/release/x86_release.sh
  '
```

`make release` depends on `sbom`, writes `dist/harnessos-<version>.tar.gz`,
`.sha256` and `.sig`.

## 3. Build and release — ARM64

```sh
docker run --rm --platform linux/arm64 \
  -v "$PWD:/work" -w /work \
  -e HARNESSOS_PRODUCTION=1 \
  -e HARNESSOS_TRUST_DIR=/work/image/trust/prod \
  harnessos-build-arm64 bash -lc '
    set -euo pipefail
    make -f Makefile arm64-rust arm64-rootfs arm64-slots arm64-disk \
      arm64-installer-iso arm64-boot arm64-model arm64-sbom
    SIGNING_KEY=/tmp/release.pem make -f Makefile arm64-release
  '
RELEASE_PUBKEY=/path/release.pub make arm64-release-test
```

## 4. Verify before publishing

- [ ] `./tests/release/trust_separation.sh` passes.
- [ ] `make sbom` twice produces byte-identical `sbom.json` and `SHA256SUMS`.
- [ ] `RELEASE_PUBKEY=... ./tests/release/x86_release.sh` and
      `RELEASE_PUBKEY=... ./tests/release/arm64_release.sh` pass:
      bundle `verify.sh`, SBOM hashes, signature verification, tamper rejection,
      and SMOKE boot.
- [ ] `verify-release-signature.sh dist/<artifact>.tar.gz release.pub` passes.
- [ ] No dev `agent.pub`/`tool.pub`/`runtime.pub`, `.seed`, `*.key`, `*.pem`, or
      provider secrets (`sk-*`) are present in the bundle, image, or SBOM.
- [ ] The SBOM lists `type: "trust"` entries for `agent.pub`, `tool.pub`,
      `runtime.pub` and their hashes match the production trust directory
      (`PROD_TRUST_DIR=...` when running the architecture release gate).
- [ ] Production-trust guest gate passes on both architectures: image boots,
      built-in manifests are production-signed, dev-signed tool/runtime/agent
      packages are rejected and production-signed packages are accepted
      (`tests/release/production_trust.py`).
- [ ] Only the production agent/tool/runtime public keys are in the image;
      `HARNESSOS_AGENT_SIGNING_SEED` was supplied at build time and does not
      appear in the image/SBOM/logs.
- [ ] `bash scripts/prepublish-check.sh` is green on a clean tree.
- [ ] `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`
      are green.
- [ ] README/INSTALL instructions match the produced artifacts.

## Reproducibility scope

Verified byte-for-byte reproducible from the same inputs and
`SOURCE_DATE_EPOCH`:

- `sbom.json` and `SHA256SUMS`;
- release `.tar.gz` archive (normalized order, owners, mtimes, gzip header);
- release Ed25519 signature (deterministic).

Not claimed: independent rebuilds of the OS images themselves (rootfs/slots/GPT
disk) are not guaranteed byte-identical because ext4/VFAT UUIDs, filesystem
timestamps and native kernel/llama.cpp build metadata vary. Release builds pin
source/version inputs and record artifact digests in the SBOM; full OS-image
reproducibility needs a separate deterministic-build project.

## Stage 5 developer build
- [ ] `tests/release/skills_api.py` on x86_64 and ARM64: skills/policy, `dev.build -> pkg.sign -> dev.install`.
- [ ] `tests/ui/stage4_check.js` (agent skills/policy and System -> Skills UI).
- [ ] `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `scripts/check-i18n.py`.
