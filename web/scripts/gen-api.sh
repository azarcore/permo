#!/usr/bin/env bash
# Regenerates src/api/schema.d.ts from the server's OpenAPI document.
# The document is static (`permo openapi` prints it): no server or database
# is started. Run by hand after API changes and commit the result.
# An optional argument writes elsewhere (an absolute path): scripts/check.sh
# generates into a temp file and fails if it differs from the committed one.
set -euo pipefail
out="${1:-src/api/schema.d.ts}"
cd "$(dirname "$0")/.."
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
cargo run -q -p permo-cli -- openapi > "$tmp"
pnpm exec openapi-typescript "$tmp" -o "$out"
