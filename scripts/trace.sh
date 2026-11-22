#!/usr/bin/env bash
# Checks that every safety requirement id in docs/safety/requirements.md has a
# test function named with the matching prefix (SR-ENG-001 -> sr_eng_001_).
set -euo pipefail
cd "$(dirname "$0")/.."

req=docs/safety/requirements.md
[ -f "$req" ] || { echo "trace: missing $req" >&2; exit 1; }

ids=$(grep -oE 'SR-[A-Z]+-[0-9]{3}' "$req" | sort -u || true)
[ -n "$ids" ] || { echo "trace: no requirement ids found in $req" >&2; exit 1; }

missing=""
count=0
for id in $ids; do
  count=$((count + 1))
  prefix=$(printf '%s' "$id" | tr 'A-Z' 'a-z' | tr '-' '_')_
  if ! grep -rqE "^[[:space:]]*(pub[[:space:]]+)?(async[[:space:]]+)?fn ${prefix}" crates modules --include='*.rs'; then
    missing="$missing $id"
  fi
done

if [ -n "$missing" ]; then
  echo "trace: requirements without a test:" >&2
  for id in $missing; do echo "  $id" >&2; done
  exit 1
fi
echo "trace: all $count requirements have tests"
