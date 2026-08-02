#!/usr/bin/env bash
# Builds the redline CLI binary in release mode and places it where Tauri's
# externalBin mechanism expects it: src-tauri/binaries/redline-<target-triple>.
#
# Run automatically by tauri build (via beforeBuildCommand), or manually:
#   bash redline-app/scripts/build-sidecar.sh

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
BINARIES_DIR="$SCRIPT_DIR/../src-tauri/binaries"

TARGET_TRIPLE="$(rustc --print host-tuple)"
BINARY_NAME="redline-$TARGET_TRIPLE"

echo "→ Building redline binary (release, $TARGET_TRIPLE)…"
(cd "$REPO_ROOT" && cargo build --release --bin redline)

mkdir -p "$BINARIES_DIR"
cp "$REPO_ROOT/target/release/redline" "$BINARIES_DIR/$BINARY_NAME"
chmod +x "$BINARIES_DIR/$BINARY_NAME"

echo "✓ Sidecar binary placed at $BINARIES_DIR/$BINARY_NAME"
