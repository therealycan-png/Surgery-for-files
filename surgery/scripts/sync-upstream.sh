#!/usr/bin/env bash
# Moves the upstream pin to the newest ArtCraft release tag, if there is one,
# and proves our patches and tests still hold. It never touches main: the
# result is a sync/<tag> branch for CI to build and for you to review.
#
# Usage: surgery/scripts/sync-upstream.sh [--tag <artcraft-vX.Y.Z>] [--push] [--skip-android-check]
#   --skip-android-check  leave the Android compile to CI (the full APK build
#                         runs right after on the sync branch anyway)
# Exit codes:
#   0  synced (or already up to date)
#   2  a patch no longer applies   -> manual review
#   3  doc_core tests failed       -> manual review
#   4  the assembled app no longer type-checks -> manual review
# A human-readable report is written to build/sync-report.md every time.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
UPSTREAM="$ROOT/upstream"
REPORT="$ROOT/build/sync-report.md"
TAG=""
PUSH=0
ANDROID_CHECK=1

while [[ $# -gt 0 ]]; do
  case "$1" in
    --tag) TAG="$2"; shift 2 ;;
    --push) PUSH=1; shift ;;
    --skip-android-check) ANDROID_CHECK=0; shift ;;
    *) echo "unknown argument: $1" >&2; exit 64 ;;
  esac
done

mkdir -p "$ROOT/build"
report() { echo "$*" >> "$REPORT"; }
fail() { # code, title
  report ""
  report "**Result: stopped for manual review.** $2"
  report ""
  report "Assemble log:"
  report '```'
  [[ -f "$ROOT/build/assemble-report.txt" ]] && cat "$ROOT/build/assemble-report.txt" >> "$REPORT"
  report '```'
  echo "sync stopped: $2 (see build/sync-report.md)" >&2
  exit "$1"
}

current_commit="$(git -C "$UPSTREAM" rev-parse HEAD)"
current_tag="$(git -C "$UPSTREAM" describe --tags --exact-match HEAD 2>/dev/null || echo "$current_commit")"

# Find the newest release tag (artcraft-vX.Y.Z only; desktop-only tags are skipped).
git -C "$UPSTREAM" fetch --quiet --tags origin
if [[ -z "$TAG" ]]; then
  TAG="$(git -C "$UPSTREAM" tag -l 'artcraft-v*' | grep -E '^artcraft-v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -1)"
fi
[[ -n "$TAG" ]] || { echo "no artcraft-v* tags found upstream" >&2; exit 1; }

{
  echo "# Upstream sync report"
  echo ""
  echo "- Pinned now: \`$current_tag\`"
  echo "- Newest release: \`$TAG\`"
} > "$REPORT"

if [[ "$TAG" == "$current_tag" ]]; then
  report "- Already up to date. Nothing to do."
  echo "already at $TAG"
  exit 0
fi

new_commit="$(git -C "$UPSTREAM" rev-list -n1 "$TAG")"
report "- Upstream changes since the pin: $(git -C "$UPSTREAM" rev-list --count "$current_commit..$new_commit" 2>/dev/null || echo '?') commits"

# Which of the files our patches touch did upstream change? Those are the risky ones.
touched="$(grep -h '^+++ b/' "$ROOT"/surgery/patches/*.patch 2>/dev/null | sed 's#^+++ b/##' | sort -u || true)"
if [[ -n "$touched" ]]; then
  changed="$(git -C "$UPSTREAM" diff --name-only "$current_commit" "$new_commit" -- $touched 2>/dev/null || true)"
  report "- Files we patch that upstream changed: ${changed:-none}"
fi

# 1. Patches still apply?
"$ROOT/surgery/scripts/assemble.sh" --upstream-ref "$new_commit" || fail 2 "A patch no longer applies to $TAG."
report "- Patches: all apply"

# 2. Our engine tests (fast, host only).
( cd "$ROOT/surgery" && cargo test --quiet -p doc_core ) >> "$ROOT/build/assemble-report.txt" 2>&1 \
  || fail 3 "doc_core tests failed."
report "- doc_core tests: pass"

# 3. The assembled app still type-checks for Android.
if [[ $ANDROID_CHECK -eq 1 ]]; then
  # shellcheck source=android-env.sh
  source "$ROOT/surgery/scripts/android-env.sh"
  ( cd "$ROOT/build/artcraft" && SQLX_OFFLINE=true cargo check --quiet -p artcraft --target aarch64-linux-android ) \
    >> "$ROOT/build/assemble-report.txt" 2>&1 || fail 4 "The app no longer compiles for Android against $TAG."
  report "- Android type-check: pass"
else
  report "- Android type-check: left to the CI build"
fi

# 4. Record the new pin on a sync branch.
branch="sync/$TAG"
git -C "$ROOT" checkout -B "$branch"
git -C "$UPSTREAM" checkout --quiet "$new_commit"
echo "$TAG $new_commit" > "$ROOT/surgery/upstream.lock"
git -C "$ROOT" add upstream surgery/upstream.lock
git -C "$ROOT" commit -qm "Sync upstream ArtCraft to $TAG"
report "- Branch: \`$branch\` (CI builds the APK as a draft release)"
report ""
report "**Result: ready for review.**"

if [[ $PUSH -eq 1 ]]; then
  git -C "$ROOT" push -u origin "$branch"
fi
echo "synced to $TAG on $branch"
