#!/bin/bash
# build-reader-binary.sh — produce the canonical lamboot-reader binary
# for distribution alongside the source tarball.
#
# Default target: x86_64-unknown-linux-musl (static-PIE).
#
# Why musl: a glibc-linked binary built on the Debian forky build host
# (glibc 2.39) cannot run on RHEL 9.x (glibc 2.34), openSUSE Leap 15.x
# (glibc 2.31), or any older LTS distro. The static-musl binary runs
# everywhere we've tested (debway, archie, tumbleweed, fedora-gnome,
# rhel97, ubu25-gnome, manjaro-kde, fifi/kali, pve1 bare-metal) without
# pulling in distro-specific runtime deps.
#
# Why not docker / official Rust builder images: the build environment
# is the founder's workstation; we trust the local Rust toolchain. The
# alternative would be reproducible builds in a sandbox — that's a
# separate concern for a future v0.8.x release pipeline.
#
# Outputs:
#   build/reader/lamboot-reader-${VERSION}-x86_64-unknown-linux-musl
#   build/reader/lamboot-reader-${VERSION}-x86_64-unknown-linux-musl.sha256
#   build/reader/lamboot-reader-${VERSION}-x86_64-unknown-linux-musl.tar.gz
#   build/reader/lamboot-reader-${VERSION}-x86_64-unknown-linux-musl.tar.gz.sha256

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BUILD_DIR="${REPO_ROOT}/build/reader"
TARGET="${TARGET:-x86_64-unknown-linux-musl}"

readonly RED=$'\033[0;31m'
readonly GREEN=$'\033[0;32m'
readonly YELLOW=$'\033[0;33m'
readonly RESET=$'\033[0m'

fail() { printf '%s[fail]%s %s\n' "$RED" "$RESET" "$1" >&2; exit 1; }
warn() { printf '%s[warn]%s %s\n' "$YELLOW" "$RESET" "$1" >&2; }
ok()   { printf '%s[ok]%s %s\n' "$GREEN" "$RESET" "$1"; }

# ── Preflight ───────────────────────────────────────────────────────────

command -v cargo >/dev/null 2>&1 || fail "cargo not found on PATH; install Rust via rustup"
command -v sha256sum >/dev/null 2>&1 || fail "sha256sum not found"

# Verify the target is installed; install it if not.
if ! rustup target list --installed 2>/dev/null | grep -q "^${TARGET}$"; then
    ok "Installing rustup target ${TARGET}…"
    rustup target add "${TARGET}" \
        || fail "rustup target add ${TARGET} failed"
fi

# Extract the workspace version.
VERSION=$(grep -oE 'version = "[0-9]+\.[0-9]+\.[0-9]+[^"]*"' "${REPO_ROOT}/Cargo.toml" \
    | head -1 | cut -d'"' -f2)
[[ -n "${VERSION}" ]] || fail "cannot extract version from Cargo.toml"

ok "Building lamboot-reader v${VERSION} for ${TARGET}"

# ── Build ───────────────────────────────────────────────────────────────

cd "${REPO_ROOT}"
cargo build --release --target "${TARGET}" -p lamboot-reader \
    || fail "cargo build failed"

BIN_PATH="${REPO_ROOT}/target/${TARGET}/release/lamboot-reader"
[[ -x "${BIN_PATH}" ]] || fail "expected binary not at ${BIN_PATH}"

# Verify it really is static-PIE on the musl target (sanity check).
if [[ "${TARGET}" == *musl* ]]; then
    if ! file "${BIN_PATH}" | grep -qiE 'static[-_]pie|statically linked'; then
        warn "binary at ${BIN_PATH} doesn't look statically linked:"
        file "${BIN_PATH}" | sed 's/^/  /'
    fi
fi

# ── Third-party license notices ─────────────────────────────────────────
# MIT/Apache require carrying dependency notices in binary distributions, and
# distro packaging hard-requires it. Generated from the lockfile via cargo-about.
NOTICES="${REPO_ROOT}/THIRD_PARTY_NOTICES.md"
if command -v cargo-about >/dev/null 2>&1; then
    ( cd "${REPO_ROOT}" && cargo about generate about.hbs --all-features > "${NOTICES}" ) \
        || fail "cargo about generate failed (refine about.toml if a dep license is rejected)"
    ok "Generated THIRD_PARTY_NOTICES.md"
else
    warn "cargo-about not found ('cargo install cargo-about'); reusing existing THIRD_PARTY_NOTICES.md"
    [[ -f "${NOTICES}" ]] || fail "no cargo-about and no committed THIRD_PARTY_NOTICES.md to ship"
fi

# ── Package ─────────────────────────────────────────────────────────────

rm -rf "${BUILD_DIR}"
mkdir -p "${BUILD_DIR}"

ARTIFACT_NAME="lamboot-reader-${VERSION}-${TARGET}"
ARTIFACT_BIN="${BUILD_DIR}/${ARTIFACT_NAME}"
ARTIFACT_TAR="${BUILD_DIR}/${ARTIFACT_NAME}.tar.gz"

# Stripped binary, as-is.
cp "${BIN_PATH}" "${ARTIFACT_BIN}"

# Tarball: binary + LICENSE files + README excerpt + SHA256.
STAGE="${BUILD_DIR}/stage"
mkdir -p "${STAGE}"
cp "${BIN_PATH}" "${STAGE}/lamboot-reader"
for lic in LICENSE-MIT LICENSE-APACHE THIRD_PARTY_NOTICES.md; do
    [[ -f "${REPO_ROOT}/${lic}" ]] && cp "${REPO_ROOT}/${lic}" "${STAGE}/"
done

# Brief inline README so the tarball is self-explanatory.
cat > "${STAGE}/README.txt" <<EOF
lamboot-reader v${VERSION}
Target: ${TARGET}
Built:  $(date -u +%Y-%m-%dT%H:%M:%SZ)

Install:

  sudo install -m 0755 lamboot-reader /usr/local/bin/lamboot-reader

Run:

  lamboot-reader --help
  sudo lamboot-reader audit
  sudo lamboot-reader --json audit | jq .

This is the static-PIE musl build, intended to run on any glibc-based
distro (any LTS from 2018+) without runtime dependencies. If you prefer
a glibc-linked binary native to your distro, install via your distro's
package manager (Copr lamco/lamboot-tools on RPM-family, PPA
ppa:lamco/lamboot-tools on Ubuntu).

Source: https://github.com/lamco-admin/lamboot-tools
SPEC:   docs/SPEC-LAMBOOT-CAPCHECK-V1.md
EOF

tar -C "${STAGE}" -czf "${ARTIFACT_TAR}" "."
rm -rf "${STAGE}"

# SHA256s
sha256sum "${ARTIFACT_BIN}" | sed "s|${BUILD_DIR}/||" > "${ARTIFACT_BIN}.sha256"
sha256sum "${ARTIFACT_TAR}" | sed "s|${BUILD_DIR}/||" > "${ARTIFACT_TAR}.sha256"

# ── Report ──────────────────────────────────────────────────────────────

bin_size=$(du -h "${ARTIFACT_BIN}" | cut -f1)
tar_size=$(du -h "${ARTIFACT_TAR}" | cut -f1)
bin_sha=$(awk '{print $1}' "${ARTIFACT_BIN}.sha256")
tar_sha=$(awk '{print $1}' "${ARTIFACT_TAR}.sha256")

cat <<EOF

${GREEN}=== Release binary ready ===${RESET}

  Binary:   ${ARTIFACT_BIN}
             size:   ${bin_size}
             sha256: ${bin_sha}

  Tarball:  ${ARTIFACT_TAR}
             size:   ${tar_size}
             sha256: ${tar_sha}

  Target:   ${TARGET}
  Version:  ${VERSION}

Smoke test:
  ${ARTIFACT_BIN} --version
  ${ARTIFACT_BIN} --capabilities | jq .

Next steps for a release:
  1. Upload binary + tarball + .sha256 files alongside the source tarball:
     gh release upload v${VERSION} \\
         ${ARTIFACT_BIN}{,.sha256} \\
         ${ARTIFACT_TAR}{,.sha256}
  2. Verify with: sha256sum -c on a target system.

EOF

exit 0
