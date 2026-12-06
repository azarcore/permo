#!/usr/bin/env bash
# Prints the sorted, unique names of every outcome error the server can
# record (the `error:<Name>` of an outcome). With --check, compares them with
# web/src/help/errorNames.json (the list the in-app help is tested against)
# and exits 1 printing the difference. With --json, prints the names as the
# JSON array committed in that file.
set -euo pipefail
cd "$(dirname "$0")/.."

# Names recorded outside `error_name` and `error("...")`. Each was verified
# with grep in crates/.
EXTRA=(
  InvalidPack            # permo-events/src/state.rs activation_error: a pack that fails to load
  SignatureRequired      # permo-events/src/state.rs signature_error: no signature on a signable command
  StatementMismatch      # permo-events/src/state.rs signature_error: hash/id/version is not the active statement
  ReauthenticationStale  # permo-events/src/state.rs signature_error: re-authentication older than 120 s
)

names() {
  awk '/pub fn error_name/{on=1} on&&/=> "/{ if (match($0, /=> "[A-Za-z]+"/)) print substr($0, RSTART+4, RLENGTH-5) } on&&/^}/{exit}' \
    crates/permo-events/src/dto.rs
  grep -rhoE 'error\("[A-Za-z]+"\)' crates/permo-events/src crates/permo-service/src | sed -E 's/error\("([A-Za-z]+)"\)/\1/' || true
  printf '%s\n' "${EXTRA[@]}"
}

list="$(names | LC_ALL=C sort -u)"

if [ "${1:-}" = "--check" ]; then
  committed="$(node -e 'console.log(JSON.parse(require("fs").readFileSync("web/src/help/errorNames.json","utf8")).join("\n"))')"
  if ! diff_out="$(diff <(printf '%s\n' "$committed") <(printf '%s\n' "$list"))"; then
    printf '%s\n' "$diff_out" >&2
    echo "error: web/src/help/errorNames.json is out of date (< committed, > server)." >&2
    echo "       Regenerate it with: scripts/error-names.sh --json > web/src/help/errorNames.json, then add help for new names." >&2
    exit 1
  fi
elif [ "${1:-}" = "--json" ]; then
  printf '%s\n' "$list" | node -e 'const l=require("fs").readFileSync(0,"utf8").split("\n").filter(Boolean);console.log(JSON.stringify(l,null,2))'
else
  printf '%s\n' "$list"
fi
