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
# The test-only engine variant 0.6.1-test (breaking upgrades). No
# dependency enables `permo-events/test-engine-variant`, so it is built separately.
cargo clippy -p permo-events --all-targets --features test-engine-variant -- -D warnings
cargo test -p permo-events --features test-engine-variant
# The server built on that variant (a newer build of a rolling upgrade): only
# its dedicated test file, never the default workspace tests.
cargo clippy -p permo-server --features engine-variant-tests --test variant -- -D warnings
cargo test -p permo-server --features engine-variant-tests --test variant
# The CLI built on that variant (verify of segments, --recheck): its dedicated
# test file only.
cargo clippy -p permo-cli --features engine-variant-tests --test variant -- -D warnings
cargo test -p permo-cli --features engine-variant-tests --test variant
if command -v cargo-deny >/dev/null 2>&1; then
  cargo deny check
else
  echo "warning: cargo-deny not installed; skipping licence/advisory checks" >&2
fi
scripts/trace.sh --self-test
scripts/trace.sh
# The help's list of outcome error names must match the server's.
scripts/error-names.sh --check
# The demo publisher pushes only to github.com/azarcore/permo.
scripts/publish-demo.sh --self-test >/dev/null
# Web UI: lint, strict typecheck and unit tests (lockfile must be current).
if [ -d web ]; then
  pnpm -C web install --frozen-lockfile
  # The committed API types must match the server's OpenAPI document.
  schema_dir="$(mktemp -d)"
  if ! web/scripts/gen-api.sh "$schema_dir/schema.d.ts" >"$schema_dir/log" 2>&1; then
    cat "$schema_dir/log" >&2
    rm -rf "$schema_dir"
    echo "error: could not generate the API schema (web/scripts/gen-api.sh)." >&2
    exit 1
  fi
  if ! diff -u web/src/api/schema.d.ts "$schema_dir/schema.d.ts"; then
    rm -rf "$schema_dir"
    echo "error: web/src/api/schema.d.ts is out of date with the server's OpenAPI document." >&2
    echo "       Regenerate it with: (cd web && scripts/gen-api.sh), then commit the result." >&2
    exit 1
  fi
  rm -rf "$schema_dir"
  pnpm -C web lint
  pnpm -C web typecheck
  pnpm -C web test
fi
