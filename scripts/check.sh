#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Site actors rely on unwinding panics (caught, then restarted from the log).
if grep -E 'panic\s*=\s*"abort"' Cargo.toml; then
  echo "error: Cargo.toml sets panic = \"abort\"; profiles must unwind." >&2
  exit 1
fi
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
# Store tests need PostgreSQL; they are never skipped.
if [ -z "${DATABASE_URL:-}" ]; then
  if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
    echo "error: DATABASE_URL is unset and Docker is unavailable; the PostgreSQL store tests cannot run." >&2
    echo "       Set DATABASE_URL to a PostgreSQL superuser URL, or start Docker so scripts/test-db.sh can provide one." >&2
    exit 1
  fi
  scripts/test-db.sh up
  export DATABASE_URL=postgres://postgres:permo@localhost:55432/postgres
fi
cargo test --workspace
if command -v cargo-deny >/dev/null 2>&1; then
  cargo deny check
else
  echo "warning: cargo-deny not installed; skipping licence/advisory checks" >&2
fi
scripts/trace.sh
# Web UI: lint, strict typecheck and unit tests (lockfile must be current).
if [ -d web ]; then
  pnpm -C web install --frozen-lockfile
  pnpm -C web lint
  pnpm -C web typecheck
  pnpm -C web test
fi
