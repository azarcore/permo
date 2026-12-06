#!/usr/bin/env bash
# End-to-end browser tests against a real server: a fresh database
# permo_e2e_<random> on the test PostgreSQL (scripts/test-db.sh), the demo
# seed, two `permo serve` instances on that one database (A on a free port,
# B on another, exported as PERMO_E2E_BASE_URL_B for the multi-instance test)
# with the built web app, then Playwright (installed Google Chrome). Both
# servers are stopped and the database dropped on exit, whatever happens.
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
# The normal build carries no demo code and no sample data (pnpm build:demo does).
if grep -rqE 'demo_read_only|demo_not_recorded' web/dist || [ -e web/dist/demo ]; then
  echo "error: the normal web build contains demo code or data." >&2
  exit 1
fi
cargo build -q -p permo-cli
PERMO="$(pwd)/target/debug/permo"

SERVER=""
SERVER_B=""
CONFIG=""
CONFIG_B=""
LOG=""
LOG_B=""
cleanup() {
  status=$?
  for pid in "$SERVER" "$SERVER_B"; do
    if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
      kill -TERM "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  psql "$PG/postgres" -qc "DROP DATABASE IF EXISTS \"$DB_NAME\" WITH (FORCE)" >/dev/null 2>&1 || true
  if [ "$status" -ne 0 ] && [ -n "$LOG" ] && [ -s "$LOG" ]; then
    echo "== server log (last 40 lines)" >&2
    tail -n 40 "$LOG" >&2
  fi
  if [ "$status" -ne 0 ] && [ -n "$LOG_B" ] && [ -s "$LOG_B" ]; then
    echo "== server B log (last 40 lines)" >&2
    tail -n 40 "$LOG_B" >&2
  fi
  rm -f "$CONFIG" "$LOG" "$CONFIG_B" "$LOG_B"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

echo "== database $DB_NAME"
psql "$PG/postgres" -qc "CREATE DATABASE \"$DB_NAME\""
node scripts/demo-seed.mjs accounts --permo "$PERMO" --db "$DB" >/dev/null

free_port() {
  node -e 'const s=require("net").createServer();s.listen(0,"127.0.0.1",()=>{process.stdout.write(String(s.address().port));s.close()})'
}
PORT="$(free_port)"
PORT_B="$(free_port)"
while [ "$PORT_B" = "$PORT" ]; do PORT_B="$(free_port)"; done
BASE="http://127.0.0.1:$PORT"
BASE_B="http://127.0.0.1:$PORT_B"
CONFIG="$(mktemp -t permo-e2e.XXXXXX)"
LOG="$(mktemp -t permo-e2e-log.XXXXXX)"
CONFIG_B="$(mktemp -t permo-e2e-b.XXXXXX)"
LOG_B="$(mktemp -t permo-e2e-log-b.XXXXXX)"
write_config() { # <file> <port>
  cat >"$1" <<TOML
bind = "127.0.0.1:$2"
web_root = "$(pwd)/web/dist"
tick_interval_secs = 5
TOML
}
write_config "$CONFIG" "$PORT"
write_config "$CONFIG_B" "$PORT_B"

wait_healthy() { # <base url> <pid>
  for _ in $(seq 1 100); do
    if curl -sf "$1/api/health" >/dev/null; then return 0; fi
    if ! kill -0 "$2" 2>/dev/null; then
      echo "error: the server did not start" >&2
      exit 1
    fi
    sleep 0.2
  done
  echo "error: the server at $1 did not become healthy in time" >&2
  exit 1
}

# A starts first and migrates; B starts once A answers.
echo "== server A on $BASE"
PERMO_DATABASE_URL="$DB" RUST_LOG="${RUST_LOG:-warn}" "$PERMO" serve --config "$CONFIG" >"$LOG" 2>&1 &
SERVER=$!
wait_healthy "$BASE" "$SERVER"
echo "== server B on $BASE_B (same database)"
PERMO_DATABASE_URL="$DB" RUST_LOG="${RUST_LOG:-warn}" "$PERMO" serve --config "$CONFIG_B" >"$LOG_B" 2>&1 &
SERVER_B=$!
wait_healthy "$BASE_B" "$SERVER_B"
node scripts/demo-seed.mjs scenario --permo "$PERMO" --db "$DB" --base "$BASE" >/dev/null

echo "== playwright ($PROJECT)"
PERMO_E2E_BASE_URL="$BASE" PERMO_E2E_BASE_URL_B="$BASE_B" pnpm -C web exec playwright test --project="$PROJECT" ${EXTRA[@]+"${EXTRA[@]}"}
