#!/usr/bin/env bash
# Checks that every safety requirement id in docs/safety/requirements.md has a
# test function named with the matching prefix (SR-ENG-001 -> sr_eng_001_):
# a Rust test fn in crates/ or modules/, or a test name in web/src or web/e2e.
set -euo pipefail
cd "$(dirname "$0")/.."

req=docs/safety/requirements.md
[ -f "$req" ] || { echo "trace: missing $req" >&2; exit 1; }

ids=$(grep -oE 'SR-[A-Z]+-[0-9]{3}' "$req" | sort -u || true)
[ -n "$ids" ] || { echo "trace: no requirement ids found in $req" >&2; exit 1; }

# Web test sources that exist (web/e2e arrives with the end-to-end tests).
web_dirs=()
for d in web/src web/e2e; do
  [ -d "$d" ] && web_dirs+=("$d")
done

missing=""
count=0
for id in $ids; do
  count=$((count + 1))
  prefix=$(printf '%s' "$id" | tr 'A-Z' 'a-z' | tr '-' '_')_
  # Rust: a test fn; web: a Vitest/Playwright test name (it("sr_web_001_..."));
  # skipped or todo web tests (it.skip, it.todo) do not count.
  if ! grep -rqE "^[[:space:]]*(pub[[:space:]]+)?(async[[:space:]]+)?fn ${prefix}" crates modules --include='*.rs' \
    && ! { [ ${#web_dirs[@]} -gt 0 ] && grep -rqE "\b(it|test)(\.only)?\([[:space:]]*[\"'\`]${prefix}" "${web_dirs[@]}" --include='*.ts' --include='*.tsx'; }; then
    missing="$missing $id"
  fi
done

if [ -n "$missing" ]; then
  echo "trace: requirements without a test:" >&2
  for id in $missing; do echo "  $id" >&2; done
  exit 1
fi
echo "trace: all $count requirements have tests"
