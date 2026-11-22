#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
if command -v cargo-deny >/dev/null 2>&1; then
  cargo deny check
else
  echo "warning: cargo-deny not installed; skipping licence/advisory checks" >&2
fi
scripts/trace.sh
