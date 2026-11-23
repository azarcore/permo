#!/usr/bin/env bash
# One-command Permo demo: builds the web app and the server, seeds the demo
# building (people, roles, gas-line work active in the level 2 plant room)
# and serves it at http://127.0.0.1:8080 until Ctrl-C.
#
#   scripts/demo.sh [--db <postgres url>] [--bind <host:port>]
#
# Default database: postgres://postgres:permo@localhost:55432/permo_demo (the
# scripts/test-db.sh container); it is created if absent and reused on a
# re-run. Demo accounts (root, alice, bob, ivan, olga, fiona, gary) share one
# TEST-ONLY password, recorded in scripts/demo-seed.mjs (DEMO_PASSWORD).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
. scripts/psql.sh

DB=postgres://postgres:permo@localhost:55432/permo_demo
BIND=127.0.0.1:8080
while [ $# -gt 0 ]; do
  case "$1" in
    --db) DB="$2"; shift 2 ;;
    --bind) BIND="$2"; shift 2 ;;
    *) echo "usage: $0 [--db <url>] [--bind <host:port>]" >&2; exit 2 ;;
  esac
done

DB_NAME="${DB##*/}"
DB_NAME="${DB_NAME%%\?*}"
if [ "$DB_NAME" = "permo_preview" ]; then
  echo "error: refusing to use the permo_preview database" >&2
  exit 2
fi

echo "== building the web app and the server"
pnpm -C web install --frozen-lockfile >/dev/null
pnpm -C web build >/dev/null
cargo build -q -p permo-cli
PERMO=target/debug/permo

echo "== database $DB_NAME"
ADMIN_DB="${DB%/*}/postgres"
if [ "$(psql "$ADMIN_DB" -tAc "SELECT 1 FROM pg_database WHERE datname = '$DB_NAME'")" != "1" ]; then
  psql "$ADMIN_DB" -qc "CREATE DATABASE \"$DB_NAME\""
  echo "created $DB_NAME"
fi

echo "== people and pack"
node scripts/demo-seed.mjs accounts --permo "$PERMO" --db "$DB"

CONFIG="$(mktemp -t permo-demo.XXXXXX)"
cat >"$CONFIG" <<EOF
bind = "$BIND"
web_root = "$(pwd)/web/dist"
tick_interval_secs = 10
EOF

SERVER=""
cleanup() {
  if [ -n "$SERVER" ] && kill -0 "$SERVER" 2>/dev/null; then
    kill -TERM "$SERVER" 2>/dev/null || true
    wait "$SERVER" 2>/dev/null || true
  fi
  rm -f "$CONFIG"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

echo "== starting the server on $BIND"
PERMO_DATABASE_URL="$DB" RUST_LOG="${RUST_LOG:-warn}" "$PERMO" serve --config "$CONFIG" &
SERVER=$!
for _ in $(seq 1 100); do
  if curl -sf "http://$BIND/api/health" >/dev/null; then break; fi
  if ! kill -0 "$SERVER" 2>/dev/null; then
    echo "error: the server did not start" >&2
    exit 1
  fi
  sleep 0.2
done

echo "== demo site and starting scenario"
node scripts/demo-seed.mjs scenario --permo "$PERMO" --db "$DB" --base "http://$BIND"

cat <<EOF

Permo demo running: http://$BIND
Sign in as alice (requester), bob (area authority), ivan (issuer),
olga (override authority), fiona (fire watch), gary (gas tester) or root
(site admin). Password: see DEMO_PASSWORD in scripts/demo-seed.mjs
(test-only). Ctrl-C stops the server.
EOF
wait "$SERVER"
