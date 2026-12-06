#!/usr/bin/env bash
# One-command Permo demo: builds the web app and the server, seeds the demo
# building (people, roles, gas-line work active in the level 2 plant room)
# and serves it at http://127.0.0.1:8080 until Ctrl-C.
#
#   scripts/demo.sh [--db <postgres url>] [--bind <host:port>] [--instances N]
#
# --instances N starts N servers on one database, on consecutive ports from
# the bind port (8080, 8081, ...), and prints every URL; any of them accepts
# writes and the others follow (see docs/operations.md). Default 1.
#
# Default database: postgres://postgres:permo@localhost:55432/permo_demo (the
# scripts/test-db.sh container); it is created if absent and reused on a
# re-run. Demo accounts (root, alice, bob, ivan, olga, fiona, gary, iris, cara) share one
# TEST-ONLY password, recorded in scripts/demo-seed.mjs (DEMO_PASSWORD).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
. scripts/psql.sh

DB=postgres://postgres:permo@localhost:55432/permo_demo
BIND=127.0.0.1:8080
INSTANCES=1
while [ $# -gt 0 ]; do
  case "$1" in
    --db) DB="$2"; shift 2 ;;
    --bind) BIND="$2"; shift 2 ;;
    --instances) INSTANCES="$2"; shift 2 ;;
    *) echo "usage: $0 [--db <url>] [--bind <host:port>] [--instances N]" >&2; exit 2 ;;
  esac
done
case "$INSTANCES" in
  ''|*[!0-9]*|0) echo "error: --instances must be a positive number" >&2; exit 2 ;;
esac
HOST="${BIND%:*}"
FIRST_PORT="${BIND##*:}"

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

SERVERS=()
CONFIGS=()
cleanup() {
  for pid in ${SERVERS[@]+"${SERVERS[@]}"}; do
    if kill -0 "$pid" 2>/dev/null; then
      kill -TERM "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  rm -f ${CONFIGS[@]+"${CONFIGS[@]}"}
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# The first instance starts (and migrates) before the others.
URLS=()
for n in $(seq 0 $((INSTANCES - 1))); do
  addr="$HOST:$((FIRST_PORT + n))"
  config="$(mktemp -t permo-demo.XXXXXX)"
  CONFIGS+=("$config")
  cat >"$config" <<TOML
bind = "$addr"
web_root = "$(pwd)/web/dist"
tick_interval_secs = 10
TOML
  echo "== starting the server on $addr"
  PERMO_DATABASE_URL="$DB" RUST_LOG="${RUST_LOG:-warn}" "$PERMO" serve --config "$config" &
  pid=$!
  SERVERS+=("$pid")
  URLS+=("http://$addr")
  healthy=0
  for _ in $(seq 1 100); do
    if curl -sf "http://$addr/api/health" >/dev/null; then healthy=1; break; fi
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "error: the server on $addr did not start" >&2
      exit 1
    fi
    sleep 0.2
  done
  if [ "$healthy" -ne 1 ]; then
    echo "error: the server on $addr did not become healthy in time" >&2
    exit 1
  fi
done

echo "== demo site and starting scenario"
node scripts/demo-seed.mjs scenario --permo "$PERMO" --db "$DB" --base "${URLS[0]}"

echo
if [ "$INSTANCES" -eq 1 ]; then
  echo "Permo demo running: ${URLS[0]}"
else
  echo "Permo demo running on $INSTANCES instances of one database (any of them accepts writes):"
  for u in "${URLS[@]}"; do echo "  $u"; done
fi
cat <<EOF
Sign in as alice (requester), bob (area authority), ivan (issuer),
olga (override authority), fiona (fire watch), gary (gas tester),
iris (isolation authority), cara (competency assessor) or root (site admin). Password: see DEMO_PASSWORD in scripts/demo-seed.mjs
(test-only). Ctrl-C stops the server(s).
EOF
# Stay until Ctrl-C, but notice any instance dying (not only the first).
while true; do
  for pid in "${SERVERS[@]}"; do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "error: a server instance (pid $pid) stopped; stopping the demo" >&2
      exit 1
    fi
  done
  sleep 1
done
