#!/usr/bin/env bash
# Stage the Kiroku server sidecar binary for `tauri build --config tauri.bundle.conf.json`.
#
# Usage:
#   desktop/scripts/stage-sidecar.sh [--from /path/to/kiroku] [--target <rust-triple>]
#
# Environment overrides:
#   KIROKU_BIN_SRC   Path to an existing prebuilt `kiroku` binary (skips `cargo build`)
#   TARGET_TRIPLE    Rust target triple (defaults to host triple from `rustc -vV`)
#   CARGO_TARGET_DIR Optional Cargo target dir for building `rust/Cargo.toml`

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
BINARIES_DIR="${REPO_ROOT}/desktop/kiroku-desktop/binaries"

SRC_BIN="${KIROKU_BIN_SRC:-}"
TRIPLE="${TARGET_TRIPLE:-}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --from)
      SRC_BIN="${2:-}"
      shift 2
      ;;
    --target)
      TRIPLE="${2:-}"
      shift 2
      ;;
    -h|--help)
      sed -n '2,11p' "$0"
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      exit 1
      ;;
  esac
done

if [[ -z "${TRIPLE}" ]]; then
  TRIPLE="$(rustc -vV | awk '/^host:/ { print $2 }')"
fi
if [[ -z "${TRIPLE}" ]]; then
  echo "error: failed to detect Rust target triple via rustc -vV" >&2
  exit 1
fi

EXT=""
case "${TRIPLE}" in
  *-windows-*) EXT=".exe" ;;
esac

if [[ -z "${SRC_BIN}" ]]; then
  echo "Building kiroku release binary for ${TRIPLE}..."
  cargo build --manifest-path "${REPO_ROOT}/rust/Cargo.toml" --release --locked
  TARGET_ROOT="${CARGO_TARGET_DIR:-${REPO_ROOT}/rust/target}"
  SRC_BIN="${TARGET_ROOT}/release/kiroku${EXT}"
fi

if [[ ! -f "${SRC_BIN}" ]]; then
  echo "error: source kiroku binary not found at ${SRC_BIN}" >&2
  exit 1
fi

mkdir -p "${BINARIES_DIR}"
DEST_BIN="${BINARIES_DIR}/kiroku-${TRIPLE}${EXT}"
TMP_BIN="${DEST_BIN}.new"

rm -f "${TMP_BIN}"
cp "${SRC_BIN}" "${TMP_BIN}"
if [[ -z "${EXT}" ]]; then
  chmod 0755 "${TMP_BIN}"
fi
mv -f "${TMP_BIN}" "${DEST_BIN}"

echo "Staged Kiroku sidecar: ${DEST_BIN}"
if [[ -z "${EXT}" ]]; then
  "${DEST_BIN}" --version || true
fi
