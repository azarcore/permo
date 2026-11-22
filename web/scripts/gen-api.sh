#!/usr/bin/env bash
# Regenerates src/api/schema.d.ts from the server's OpenAPI document.
# The document is static (`permo openapi` prints it): no server or database
# is started. Run by hand after API changes and commit the result.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
cargo run -q -p permo-cli -- openapi > "$tmp"
pnpm exec openapi-typescript "$tmp" -o src/api/schema.d.ts
