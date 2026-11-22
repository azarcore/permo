#!/usr/bin/env bash
# Disposable PostgreSQL for the store tests.
#   scripts/test-db.sh up    start (or reuse) container permo-test-db on :55432
#   scripts/test-db.sh down  remove it
# DATABASE_URL=postgres://postgres:permo@localhost:55432/postgres
set -euo pipefail

NAME=permo-test-db
PORT=55432
IMAGE=postgres:17

wait_ready() {
  for _ in $(seq 1 60); do
    if command -v pg_isready >/dev/null 2>&1; then
      if pg_isready -h localhost -p "$PORT" -U postgres >/dev/null 2>&1; then
        return 0
      fi
    elif docker exec "$NAME" pg_isready -h localhost -p 5432 -U postgres >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  echo "error: PostgreSQL on localhost:$PORT did not become ready" >&2
  return 1
}

case "${1:-}" in
  up)
    if docker ps --format '{{.Names}}' | grep -qx "$NAME"; then
      :
    elif docker ps -a --format '{{.Names}}' | grep -qx "$NAME"; then
      docker start "$NAME" >/dev/null
    else
      docker run -d --name "$NAME" -e POSTGRES_PASSWORD=permo -p "$PORT:5432" "$IMAGE" >/dev/null
    fi
    wait_ready
    ;;
  down)
    if docker ps -a --format '{{.Names}}' | grep -qx "$NAME"; then
      docker rm -f "$NAME" >/dev/null
    fi
    ;;
  *)
    echo "usage: $0 up|down" >&2
    exit 2
    ;;
esac
