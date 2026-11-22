#!/usr/bin/env bash
# Checks that every safety requirement id in docs/safety/requirements.md has a
# test function named with the matching prefix (SR-ENG-001 -> sr_eng_001_):
# a Rust test fn in crates/ or modules/, or a test name in web/src or web/e2e.
#
# Web tests: `it("sr_web_001_...")` / `test(...)` (or `.only`) counts; a
# skipped or todo test (`it.skip`, `it.todo`, `test.skip`, ...) does not, and
# neither does any SR test that comes after a `describe.skip(` /
# `describe.todo(` (also `describe.skipIf(`, `test.describe.skip(`) in its
# file: the rule does not work out which block encloses it, so keep SR web
# tests out of files with a skipped suite. `scripts/trace.sh --self-test`
# shows the rule on sample files.
set -euo pipefail
cd "$(dirname "$0")/.."

# True when one of the files (after the options) names a live web test
# starting with `prefix` (see the rule above).
web_test_found() {
  local prefix=$1
  shift
  awk -v prefix="$prefix" '
    FNR == 1 { skipped = 0 }
    /describe\.(skip|todo)(If)?[(]/ { skipped = 1 }
    !skipped && $0 ~ ("(^|[^A-Za-z0-9_.$])(it|test)([.]only)?[(][[:space:]]*[\"\047`]" prefix) {
      found = 1
      exit
    }
    END { exit found ? 0 : 1 }
  ' "$@"
}

if [ "${1:-}" = "--self-test" ]; then
  dir=$(mktemp -d)
  trap 'rm -rf "$dir"' EXIT
  printf '%s\n' 'describe("x", () => {' '  it("sr_tst_001_counts", () => {});' '});' >"$dir/a.test.ts"
  printf '%s\n' 'it.skip("sr_tst_002_skipped", () => {});' 'it.todo("sr_tst_002_todo");' >"$dir/b.test.ts"
  printf '%s\n' 'describe.skip("off", () => {' '  it("sr_tst_003_in_skipped_suite", () => {});' '});' >"$dir/c.test.ts"
  printf '%s\n' 'test.describe.todo("later", () => {' '  test("sr_tst_004_in_todo_suite", () => {});' '});' >"$dir/d.test.ts"
  printf '%s\n' 'test.only(`sr_tst_005_counts`, () => {});' >"$dir/e.test.ts"
  fail=0
  expect() {
    local want=$1 prefix=$2
    if web_test_found "$prefix" "$dir"/*.test.ts; then got=found; else got=missing; fi
    [ "$got" = "$want" ] || { echo "trace self-test: $prefix: expected $want, got $got" >&2; fail=1; }
  }
  expect found sr_tst_001_
  expect missing sr_tst_002_
  expect missing sr_tst_003_
  expect missing sr_tst_004_
  expect found sr_tst_005_
  [ "$fail" = 0 ] || exit 1
  echo "trace self-test: ok"
  exit 0
fi

req=docs/safety/requirements.md
[ -f "$req" ] || { echo "trace: missing $req" >&2; exit 1; }

ids=$(grep -oE 'SR-[A-Z]+-[0-9]{3}' "$req" | sort -u || true)
[ -n "$ids" ] || { echo "trace: no requirement ids found in $req" >&2; exit 1; }

# Web test sources that exist (web/e2e arrives with the end-to-end tests).
web_dirs=()
for d in web/src web/e2e; do
  [ -d "$d" ] && web_dirs+=("$d")
done

# Web test files that name an SR test at all (the rule then checks each).
web_files=()
if [ ${#web_dirs[@]} -gt 0 ]; then
  while IFS= read -r f; do
    [ -n "$f" ] && web_files+=("$f")
  done < <(grep -rlE "sr_[a-z]+_[0-9]{3}_" "${web_dirs[@]}" --include='*.ts' --include='*.tsx' || true)
fi

missing=""
count=0
for id in $ids; do
  count=$((count + 1))
  prefix=$(printf '%s' "$id" | tr 'A-Z' 'a-z' | tr '-' '_')_
  # Rust: a test fn; web: a live Vitest/Playwright test name (rule above).
  if ! grep -rqE "^[[:space:]]*(pub[[:space:]]+)?(async[[:space:]]+)?fn ${prefix}" crates modules --include='*.rs' \
    && ! { [ ${#web_files[@]} -gt 0 ] && web_test_found "$prefix" "${web_files[@]}"; }; then
    missing="$missing $id"
  fi
done

if [ -n "$missing" ]; then
  echo "trace: requirements without a test:" >&2
  for id in $missing; do echo "  $id" >&2; done
  exit 1
fi
echo "trace: all $count requirements have tests"
