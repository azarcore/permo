#!/usr/bin/env bash
# Publish the demo: build the static demo (pnpm -C web build:demo, base
# /permo/, recorded sample data, nothing saved) and push only the built files
# to the gh-pages branch of the origin remote, which GitHub Pages serves at
# https://azarcore.github.io/permo/.
#
#   scripts/publish-demo.sh             build, then publish
#   scripts/publish-demo.sh --dry-run   build and prepare the commit, print what
#                                       would be pushed, push nothing
#
# The source on main is untouched; only gh-pages changes. 404.html is a copy
# of index.html, so a deep link (/permo/sites/demo/permits/GAS-1) opened or
# reloaded on Pages loads the app instead of GitHub's 404 page. The publishing
# commit uses the project's public no-reply identity. A real publish refuses
# uncommitted changes and any origin other than github.com/azarcore/permo;
# --dry-run needs no remote at all.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$(pwd)

BRANCH=gh-pages
EXPECTED_REPO=azarcore/permo
URL=https://azarcore.github.io/permo/
NAME=azarcore
EMAIL=60815071+azarcore@users.noreply.github.com

DRY_RUN=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    *) echo "usage: $0 [--dry-run]" >&2; exit 2 ;;
  esac
done

ORIGIN=""
if [ "$DRY_RUN" -eq 0 ]; then
  ORIGIN=$(git remote get-url origin 2>/dev/null || true)
  case "$ORIGIN" in
    https://github.com/$EXPECTED_REPO | https://github.com/$EXPECTED_REPO.git | \
      git@github.com:$EXPECTED_REPO | git@github.com:$EXPECTED_REPO.git | \
      ssh://git@github.com/$EXPECTED_REPO | ssh://git@github.com/$EXPECTED_REPO.git) ;;
    "")
      echo "publish-demo: no origin remote; a real publish pushes to github.com/$EXPECTED_REPO" >&2
      exit 1
      ;;
    *)
      echo "publish-demo: origin is $ORIGIN, not github.com/$EXPECTED_REPO; refusing to publish" >&2
      exit 1
      ;;
  esac
fi

# Publish only what is committed, so the live demo matches a known commit.
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  if [ "$DRY_RUN" -eq 0 ]; then
    echo "publish-demo: you have uncommitted changes; commit them first so the demo matches a commit" >&2
    exit 1
  fi
  echo "publish-demo: note: uncommitted changes (allowed for a dry run only)"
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
