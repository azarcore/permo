#!/usr/bin/env bash
# End-to-end browser tests against a real server: a fresh database
# permo_e2e_<random> on the test PostgreSQL (scripts/test-db.sh), the demo
# seed, `permo serve` on a free port with the built web app, then Playwright
# (installed Google Chrome). The server is stopped and the database dropped
# on exit, whatever happens.
#
#   scripts/e2e.sh                 run the end-to-end tests
#   scripts/e2e.sh --screenshots   capture docs/web-ui/screenshots/ instead
#   scripts/e2e.sh -- <args>       extra Playwright arguments (e.g. -g name)
#
# PostgreSQL superuser URL: $E2E_PG (default
# postgres://postgres:permo@localhost:55432).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
. scripts/psql.sh

PROJECT=e2e
EXTRA=()
while [ $# -gt 0 ]; do
  case "$1" in
    --screenshots) PROJECT=screenshots; shift ;;
    --) shift; EXTRA=("$@"); break ;;
    *) echo "usage: $0 [--screenshots] [-- <playwright args>]" >&2; exit 2 ;;
  esac
done

PG="${E2E_PG:-postgres://postgres:permo@localhost:55432}"
DB_NAME="permo_e2e_$(node -e 'process.stdout.write(require("crypto").randomBytes(6).toString("hex"))')"
DB="$PG/$DB_NAME"

echo "== building the web app and the server"
pnpm -C web install --frozen-lockfile >/dev/null
pnpm -C web build >/dev/null
cargo build -q -p permo-cli
PERMO="$(pwd)/target/debug/permo"

SERVER=""
CONFIG=""
LOG=""
cleanup() {
  status=$?
  if [ -n "$SERVER" ] && kill -0 "$SERVER" 2>/dev/null; then
    kill -TERM "$SERVER" 2>/dev/null || true
    wait "$SERVER" 2>/dev/null || true
  fi
  psql "$PG/postgres" -qc "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)" >/dev/null 2>&1 || true
  if [ "$status" -ne 0 ] && [ -n "$LOG" ] && [ -s "$LOG" ]; then
    echo "== server log (last 40 lines)" >&2
    tail -n 40 "$LOG" >&2
  fi
  rm -f "$CONFIG" "$LOG"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

echo "== database $DB_NAME"
psql "$PG/postgres" -qc "CREATE DATABASE \"$DB_NAME\""
node scripts/demo-seed.mjs accounts --permo "$PERMO" --db "$DB" >/dev/null

PORT="$(node -e 'const s=require("net").createServer();s.listen(0,"127.0.0.1",()=>{process.stdout.write(String(s.address().port));s.close()})')"
BASE="http://127.0.0.1:$PORT"
CONFIG="$(mktemp -t permo-e2e.XXXXXX)"
LOG="$(mktemp -t permo-e2e-log.XXXXXX)"
cat >"$CONFIG" <<EOF
bind = "127.0.0.1:$PORT"
web_root = "$(pwd)/web/dist"
tick_interval_secs = 5
EOF

echo "== server on $BASE"
PERMO_DATABASE_URL="$DB" RUST_LOG="${RUST_LOG:-warn}" "$PERMO" serve --config "$CONFIG" >"$LOG" 2>&1 &
SERVER=$!
for _ in $(seq 1 100); do
  if curl -sf "$BASE/api/health" >/dev/null; then break; fi
  if ! kill -0 "$SERVER" 2>/dev/null; then
    echo "error: the server did not start" >&2
    exit 1
  fi
  sleep 0.2
done
node scripts/demo-seed.mjs scenario --permo "$PERMO" --db "$DB" --base "$BASE" >/dev/null

echo "== playwright ($PROJECT)"
PERMO_E2E_BASE_URL="$BASE" pnpm -C web exec playwright test --project="$PROJECT" ${EXTRA[@]+"${EXTRA[@]}"}
