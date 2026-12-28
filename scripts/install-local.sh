#!/usr/bin/env bash
# Local release build & atomic install helper for Kiroku CLI (`bin/kiroku`).
# On macOS, automatically signs the staged binary with `--identifier com.kiroku.cli`
# when `KIROKU_CODESIGN_IDENTITY` is set or an unexpired `"Kiroku Local Dev"` code-signing
# certificate exists in Keychain so macOS TCC grants (e.g. Removable Volumes) survive rebuilds.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="${1:-$REPO_ROOT/bin/kiroku}"
DEST_DIR="$(dirname "$DEST")"
TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/rust/target}"

mkdir -p "$DEST_DIR"

echo "[install-local] Building kiroku (release, --locked)..."
(cd "$REPO_ROOT/rust" && cargo build --release --locked)

SRC="$TARGET_DIR/release/kiroku"
if [[ ! -f "$SRC" ]]; then
  echo "[install-local] ERROR: expected release binary at $SRC" >&2
  exit 1
fi

STAGED="${DEST}.new.$$"
trap 'rm -f "$STAGED"' EXIT
cp "$SRC" "$STAGED"
chmod 755 "$STAGED"

if [[ "$(uname -s)" == "Darwin" ]]; then
  SIGN_ID="${KIROKU_CODESIGN_IDENTITY:-}"
  if [[ -z "$SIGN_ID" ]]; then
    # Prefer trusted (`-v`) "Kiroku Local Dev", else fall back to unexpired self-signed "Kiroku Local Dev"
    SIGN_ID="$(security find-identity -v -p codesigning 2>/dev/null \
      | awk -F'"' '$2 == "Kiroku Local Dev" { split($1, a, " "); print a[2]; exit }' || true)"
  fi
  if [[ -z "$SIGN_ID" ]]; then
    SIGN_ID="$(security find-identity -p codesigning 2>/dev/null \
      | grep -v -E 'CSSMERR_TP_CERT_EXPIRED|CSSMERR_TP_CERT_REVOKED' \
      | awk -F'"' '$2 == "Kiroku Local Dev" { split($1, a, " "); print a[2]; exit }' || true)"
  fi
  if [[ -n "$SIGN_ID" ]]; then
    echo "[install-local] Signing staged binary with identity $SIGN_ID (com.kiroku.cli)..."
    codesign --force --sign "$SIGN_ID" --identifier com.kiroku.cli "$STAGED"
    codesign --verify --strict "$STAGED"
  else
    echo "[install-local] Note: no KIROKU_CODESIGN_IDENTITY or 'Kiroku Local Dev' cert found; installing ad-hoc signed binary."
  fi
fi

mv -f "$STAGED" "$DEST"
trap - EXIT
echo "[install-local] Installed: $DEST ($("$DEST" --version))"
