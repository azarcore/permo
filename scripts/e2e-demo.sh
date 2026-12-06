#!/usr/bin/env bash
# Browser test of the static demo build: builds it (pnpm build:demo, base
# /permo/, with the committed recordings in web/public/demo), serves
# web/dist-demo with `vite preview` on a free port, and runs the Playwright
# project "demo" (web/e2e/demo.spec.ts) against it. No server, no database.
# The preview is stopped on exit, whatever happens.
#
#   scripts/e2e-demo.sh              run the demo test
#   scripts/e2e-demo.sh --screenshots  capture the README's docs/screenshots/ instead
#   scripts/e2e-demo.sh -- <args>    extra Playwright arguments (e.g. -g name)
set -euo pipefail
cd "$(dirname "$0")/.."

PROJECT=demo
EXTRA=()
while [ $# -gt 0 ]; do
  case "$1" in
    --screenshots) PROJECT=demo-screenshots; shift ;;
    --) shift; EXTRA=("$@"); break ;;
    *) echo "usage: $0 [--screenshots] [-- <playwright args>]" >&2; exit 2 ;;
  esac
done

echo "== building the demo"
pnpm -C web install --frozen-lockfile >/dev/null
pnpm -C web build:demo >/dev/null

# A free port that none of the local demo or preview servers use.
RESERVED=" 8080 8090 8096 8097 8098 8480 8481 "
free_port() {
  node -e 'const s=require("net").createServer();s.listen(0,"127.0.0.1",()=>{process.stdout.write(String(s.address().port));s.close()})'
}
PORT="$(free_port)"
while [[ "$RESERVED" == *" $PORT "* ]]; do PORT="$(free_port)"; done
BASE="http://127.0.0.1:$PORT"

PREVIEW=""
LOG="$(mktemp -t permo-e2e-demo.XXXXXX)"
cleanup() {
  status=$?
  if [ -n "$PREVIEW" ] && kill -0 "$PREVIEW" 2>/dev/null; then
    kill -TERM "$PREVIEW" 2>/dev/null || true
    wait "$PREVIEW" 2>/dev/null || true
  fi
  if [ "$status" -ne 0 ] && [ -s "$LOG" ]; then
    echo "== preview log (last 20 lines)" >&2
    tail -n 20 "$LOG" >&2
  fi
  rm -f "$LOG"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

echo "== demo preview on $BASE/permo/"
(cd web && exec node_modules/.bin/vite preview --base /permo/ --outDir dist-demo \
  --host 127.0.0.1 --port "$PORT" --strictPort) >"$LOG" 2>&1 &
PREVIEW=$!
for _ in $(seq 1 100); do
  if curl -sf "$BASE/permo/" >/dev/null; then break; fi
  if ! kill -0 "$PREVIEW" 2>/dev/null; then
    echo "error: the preview did not start" >&2
    exit 1
  fi
  sleep 0.2
done
curl -sf "$BASE/permo/" >/dev/null || { echo "error: the preview did not answer in time" >&2; exit 1; }

echo "== playwright ($PROJECT)"
PERMO_E2E_DEMO_URL="$BASE" pnpm -C web exec playwright test --project="$PROJECT" ${EXTRA[@]+"${EXTRA[@]}"}
