# Sourced by scripts that need psql. Defines `psql <url> <args...>`, which
# uses, in order:
#   1. psql on PATH;
#   2. a Homebrew psql that PATH misses (shells that skip the login profile);
#   3. psql inside the scripts/test-db.sh container (permo-test-db), for the
#      default localhost:55432 URLs only.
# Fails with a clear message when none of these is available.

PERMO_PSQL=""
if command -v psql >/dev/null 2>&1; then
  PERMO_PSQL="$(command -v psql)"
else
  for candidate in /opt/homebrew/bin/psql /opt/homebrew/opt/libpq/bin/psql \
    /usr/local/bin/psql /usr/local/opt/libpq/bin/psql; do
    if [ -x "$candidate" ]; then PERMO_PSQL="$candidate"; break; fi
  done
fi

PERMO_DOCKER="$(command -v docker 2>/dev/null || true)"
for candidate in /usr/local/bin/docker /opt/homebrew/bin/docker \
  /Applications/Docker.app/Contents/Resources/bin/docker; do
  if [ -z "$PERMO_DOCKER" ] && [ -x "$candidate" ]; then PERMO_DOCKER="$candidate"; fi
done

psql() {
  local url="$1"; shift
  if [ -n "$PERMO_PSQL" ]; then
    "$PERMO_PSQL" "$url" "$@"
    return
  fi
  case "$url" in
    postgres://*@localhost:55432/* | postgres://*@127.0.0.1:55432/*)
      if [ -n "$PERMO_DOCKER" ] \
        && "$PERMO_DOCKER" ps --format '{{.Names}}' 2>/dev/null | grep -qx permo-test-db; then
        local db="${url##*/}"
        db="${db%%\?*}"
        "$PERMO_DOCKER" exec -i permo-test-db psql -U postgres -d "$db" "$@"
        return
      fi
      ;;
  esac
  echo "error: psql not found (install libpq, or start scripts/test-db.sh)" >&2
  return 127
}
