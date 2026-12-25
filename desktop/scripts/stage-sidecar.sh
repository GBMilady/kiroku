#!/usr/bin/env bash
# Stage the Kiroku server sidecar binary for `tauri build --config tauri.bundle.conf.json`.
#
# Usage:
#   desktop/scripts/stage-sidecar.sh [--from /path/to/kiroku] [--target <rust-triple>] [--sha256 <hex>]
#
# Environment overrides:
#   KIROKU_BIN_SRC       Path to an existing prebuilt `kiroku` binary (skips `cargo build`)
#   TARGET_TRIPLE        Rust target triple (defaults to host triple from `rustc -vV`)
#   CARGO_TARGET_DIR     Optional Cargo target dir for building `rust/Cargo.toml`
#   KIROKU_SIDECAR_SHA256 Optional expected SHA-256 hex digest verified before atomic staging

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
BINARIES_DIR="${REPO_ROOT}/desktop/kiroku-desktop/binaries"

SRC_BIN="${KIROKU_BIN_SRC:-}"
TRIPLE="${TARGET_TRIPLE:-}"
EXPECTED_SHA256="${KIROKU_SIDECAR_SHA256:-}"
EXPLICIT_TARGET=0
if [[ -n "${TRIPLE}" ]]; then
  EXPLICIT_TARGET=1
fi

while [[ $# -gt 0 ]]; do
  case "$1" in
    --from)
      SRC_BIN="${2:-}"
      shift 2
      ;;
    --target)
      TRIPLE="${2:-}"
      EXPLICIT_TARGET=1
      shift 2
      ;;
    --sha256)
      EXPECTED_SHA256="${2:-}"
      shift 2
      ;;
    -h|--help)
      sed -n '2,12p' "$0"
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      exit 1
      ;;
  esac
done

HOST_TRIPLE="$(rustc -vV | awk '/^host:/ { print $2 }')"
if [[ -z "${HOST_TRIPLE}" ]]; then
  echo "error: failed to detect host Rust target triple via rustc -vV" >&2
  exit 1
fi
if [[ -z "${TRIPLE}" ]]; then
  TRIPLE="${HOST_TRIPLE}"
fi

EXT=""
case "${TRIPLE}" in
  *-windows-*) EXT=".exe" ;;
esac

if [[ -z "${SRC_BIN}" ]]; then
  TARGET_ROOT="${CARGO_TARGET_DIR:-${REPO_ROOT}/rust/target}"
  if [[ "${EXPLICIT_TARGET}" -eq 1 ]]; then
    echo "Building kiroku release binary for ${TRIPLE}..."
    cargo build --manifest-path "${REPO_ROOT}/rust/Cargo.toml" --release --locked --target "${TRIPLE}"
    SRC_BIN="${TARGET_ROOT}/${TRIPLE}/release/kiroku${EXT}"
  else
    echo "Building kiroku release binary for host ${TRIPLE}..."
    cargo build --manifest-path "${REPO_ROOT}/rust/Cargo.toml" --release --locked
    SRC_BIN="${TARGET_ROOT}/release/kiroku${EXT}"
  fi
fi

if [[ ! -f "${SRC_BIN}" ]]; then
  echo "error: source kiroku binary not found at ${SRC_BIN}" >&2
  exit 1
fi

compute_sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print tolower($1) }'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print tolower($1) }'
  else
    echo "error: neither sha256sum nor shasum is available" >&2
    exit 1
  fi
}

mkdir -p "${BINARIES_DIR}"
DEST_BIN="${BINARIES_DIR}/kiroku-${TRIPLE}${EXT}"
TMP_BIN="${DEST_BIN}.new"
DEST_SHA="${DEST_BIN}.sha256"
TMP_SHA="${DEST_SHA}.new"

rm -f "${TMP_BIN}" "${TMP_SHA}"
cp "${SRC_BIN}" "${TMP_BIN}"
if [[ -z "${EXT}" ]]; then
  chmod 0755 "${TMP_BIN}"
fi

ACTUAL_SHA256="$(compute_sha256 "${TMP_BIN}")"
if [[ -n "${EXPECTED_SHA256}" ]]; then
  NORM_EXPECTED="$(printf '%s' "${EXPECTED_SHA256}" | tr '[:upper:]' '[:lower:]')"
  if [[ "${ACTUAL_SHA256}" != "${NORM_EXPECTED}" ]]; then
    rm -f "${TMP_BIN}"
    echo "error: sidecar SHA-256 mismatch for ${DEST_BIN}: expected ${NORM_EXPECTED}, got ${ACTUAL_SHA256}" >&2
    exit 1
  fi
fi

printf '%s  %s\n' "${ACTUAL_SHA256}" "$(basename "${DEST_BIN}")" > "${TMP_SHA}"
mv -f "${TMP_BIN}" "${DEST_BIN}"
mv -f "${TMP_SHA}" "${DEST_SHA}"

echo "Staged Kiroku sidecar: ${DEST_BIN} (sha256=${ACTUAL_SHA256})"
echo "Wrote sidecar checksum: ${DEST_SHA}"
if [[ "${TRIPLE}" == "${HOST_TRIPLE}" ]]; then
  "${DEST_BIN}" --version
else
  echo "Skipping --version smoke check for cross-arch target (${TRIPLE} != host ${HOST_TRIPLE})"
fi
