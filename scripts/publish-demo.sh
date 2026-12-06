#!/usr/bin/env bash
# Publish the demo: build the static demo (pnpm -C web build:demo, base
# /permo/, recorded sample data, nothing saved) and push only the built files
# to the gh-pages branch of the origin remote, which GitHub Pages serves at
# https://azarcore.github.io/permo/.
#
#   scripts/publish-demo.sh             build, then publish
#   scripts/publish-demo.sh --dry-run   build and prepare the commit, print what
#                                       would be pushed, push nothing
#   scripts/publish-demo.sh --self-test checks the origin check on samples
#
# The source on main is untouched; only gh-pages changes. 404.html is a copy
# of index.html, so a deep link (/permo/sites/demo/permits/GAS-1) opened or
# reloaded on Pages loads the app instead of GitHub's 404 page. The publishing
# commit uses the project's public no-reply identity. A real publish refuses
# uncommitted changes, untracked files under web/ and any origin other than
# github.com/azarcore/permo; --dry-run needs no remote at all.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$(pwd)

BRANCH=gh-pages
EXPECTED_REPO=azarcore/permo
URL=https://azarcore.github.io/permo/
NAME=azarcore
EMAIL=60815071+azarcore@users.noreply.github.com

# Whether a remote URL is github.com/azarcore/permo: https://github.com/...,
# ssh://<user>@github.com/... or scp-style <user>@github.com:..., with or
# without .git. A user part counts only before the first / or : (an @ further
# on, in another host's path, does not make it github.com); other schemes,
# credentials in the URL and local paths are refused.
origin_ok() {
  local url=$1 rest host
  case "$url" in
    https://* | ssh://*) rest=${url#*://} ;;
    *://*) return 1 ;;
    *@*:*) rest=$url ;;
    *) return 1 ;;
  esac
  host=${rest%%[/:]*}
  case "$url" in
    https://*) [ "$host" = "github.com" ] || return 1 ;;
    *) [ "$host" = "${host#*@}" ] && return 1 # ssh and scp name a user
       rest=${rest#*@}
       host=${host#*@}
       [ "$host" = "github.com" ] || return 1 ;;
  esac
  rest=${rest#github.com}
  case "$url" in
    https://* | ssh://*) [ "${rest:0:1}" = "/" ] || return 1 ;;
    *) [ "${rest:0:1}" = ":" ] || return 1 ;;
  esac
  rest=${rest:1}
  rest=${rest%.git}
  [ "$rest" = "$EXPECTED_REPO" ]
}

# Files under web/ that git neither tracks nor ignores, one per line. The build
# reads web/, so a real publish would ship them in a demo no commit holds.
untracked_web() { git -C "$1" ls-files --others --exclude-standard -- web/; }

self_test() {
  local u=git x=x pw=secret fails=0 url
  # The user parts are variables so no address-like text sits in this file.
  for url in "https://github.com/$EXPECTED_REPO" "https://github.com/$EXPECTED_REPO.git" \
    "ssh://${u}@github.com/$EXPECTED_REPO.git" "${u}@github.com:$EXPECTED_REPO.git" "${u}@github.com:$EXPECTED_REPO"; do
    origin_ok "$url" || { echo "self-test: refused $url" >&2; fails=1; }
  done
  for url in "https://evil.example/${x}@github.com/$EXPECTED_REPO" "https://github.com.evil.example/$EXPECTED_REPO" \
    "https://${u}:${pw}@github.com/$EXPECTED_REPO" "https://github.com/someone/permo" \
    "https://github.com/$EXPECTED_REPO/extra" "github.com/$EXPECTED_REPO" "/srv/github.com/$EXPECTED_REPO" \
    "file://${u}@github.com:$EXPECTED_REPO" "ssh://github.com/$EXPECTED_REPO" "${u}@github.com/$EXPECTED_REPO" \
    "http://github.com/$EXPECTED_REPO" ""; do
    origin_ok "$url" && { echo "self-test: accepted $url" >&2; fails=1; }
  done
  # The untracked-files check: ignored files (node_modules) and files outside
  # web/ do not count; a new file under web/ does.
  local repo
  repo=$(mktemp -d)
  git -C "$repo" init --quiet
  printf 'web/node_modules/\n' >"$repo/.gitignore"
  mkdir -p "$repo/web/src" "$repo/web/node_modules/pkg"
  touch "$repo/web/node_modules/pkg/index.js" "$repo/notes.txt"
  [ -z "$(untracked_web "$repo")" ] || { echo "self-test: ignored or outside files counted as untracked under web/" >&2; fails=1; }
  touch "$repo/web/src/new.ts"
  [ "$(untracked_web "$repo")" = "web/src/new.ts" ] || { echo "self-test: an untracked file under web/ was missed" >&2; fails=1; }
  rm -rf "$repo"
  [ "$fails" -eq 0 ] && echo "publish-demo: self-test ok"
  return "$fails"
}

DRY_RUN=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --self-test) self_test; exit $? ;;
    *) echo "usage: $0 [--dry-run | --self-test]" >&2; exit 2 ;;
  esac
done

ORIGIN=""
if [ "$DRY_RUN" -eq 0 ]; then
  ORIGIN=$(git remote get-url origin 2>/dev/null || true)
  if [ -z "$ORIGIN" ]; then
    echo "publish-demo: no origin remote; a real publish pushes to github.com/$EXPECTED_REPO" >&2
    exit 1
  fi
  if ! origin_ok "$ORIGIN"; then
    echo "publish-demo: origin is $ORIGIN, not github.com/$EXPECTED_REPO; refusing to publish" >&2
    exit 1
  fi
fi

# Publish only what is committed, so the live demo matches a known commit.
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  if [ "$DRY_RUN" -eq 0 ]; then
    echo "publish-demo: you have uncommitted changes; commit them first so the demo matches a commit" >&2
    exit 1
  fi
  echo "publish-demo: note: uncommitted changes (allowed for a dry run only)"
fi
UNTRACKED=$(untracked_web "$ROOT")
if [ -n "$UNTRACKED" ]; then
  if [ "$DRY_RUN" -eq 0 ]; then
    echo "publish-demo: untracked files under web/ would be built into the demo but no commit holds them;" \
      "commit, ignore or remove them first:" >&2
    printf '%s\n' "$UNTRACKED" | sed 's/^/  /' >&2
    exit 1
  fi
  echo "publish-demo: note: untracked files under web/ (allowed for a dry run only)"
fi
COMMIT=$(git rev-parse --short HEAD)

echo "publish-demo: building the demo from $COMMIT"
pnpm -C web install --frozen-lockfile >/dev/null
pnpm -C web build:demo >/dev/null
DIST="$ROOT/web/dist-demo"
[ -f "$DIST/index.html" ] && [ -f "$DIST/demo/recordings.json" ] || {
  echo "publish-demo: the build did not produce index.html and demo/recordings.json" >&2
  exit 1
}
# Assets are addressed from /permo/, so the 404.html copy works at any depth.
grep -q '"/permo/assets/' "$DIST/index.html" || {
  echo "publish-demo: index.html does not load its assets from /permo/ (base not set?)" >&2
  exit 1
}
cp "$DIST/index.html" "$DIST/404.html"

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
SITE="$WORK/site"
if [ "$DRY_RUN" -eq 0 ] && git ls-remote --exit-code --heads origin "$BRANCH" >/dev/null 2>&1; then
  echo "publish-demo: fetching $BRANCH from origin"
  git clone --quiet --depth 1 --branch "$BRANCH" "$ORIGIN" "$SITE"
else
  # First publish (or a dry run): a branch with no history of its own.
  mkdir "$SITE"
  git -C "$SITE" init --quiet -b "$BRANCH"
fi
# Replace everything with the new build (the branch history keeps the old ones).
find "$SITE" -mindepth 1 -maxdepth 1 ! -name .git -exec rm -rf {} +
cp -R "$DIST/." "$SITE/"
touch "$SITE/.nojekyll" # serve the files as they are, without Jekyll

git -C "$SITE" add -A
if git -C "$SITE" diff --cached --quiet; then
  echo "publish-demo: the live demo is already this build; nothing to publish"
  exit 0
fi
git -C "$SITE" -c user.name="$NAME" -c user.email="$EMAIL" \
  commit --quiet -m "Publish the Permo demo (built from $COMMIT)"
git -C "$SITE" --no-pager show --stat --format='publish-demo: %s' HEAD | head -30

if [ "$DRY_RUN" -eq 1 ]; then
  echo "publish-demo: dry run, nothing pushed. Would push $DIST to the $BRANCH branch of" \
    "github.com/$EXPECTED_REPO, served at $URL"
  exit 0
fi
git -C "$SITE" push --quiet "$ORIGIN" "HEAD:$BRANCH"
echo "publish-demo: pushed. GitHub Pages updates $URL within a minute or two."
