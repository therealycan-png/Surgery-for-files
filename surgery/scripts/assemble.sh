#!/usr/bin/env bash
# Builds the work tree the app is compiled from:
#   build/artcraft = pinned upstream ArtCraft + surgery/patches + our crates.
#
# The upstream/ submodule is never modified. Everything happens in build/.
#
# Usage: surgery/scripts/assemble.sh [--upstream-ref <tag-or-commit>]
# Exit codes: 0 ok, 2 a patch no longer applies (see build/assemble-report.txt).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
UPSTREAM="$ROOT/upstream"
WORK="$ROOT/build/artcraft"
REPORT="$ROOT/build/assemble-report.txt"
PATCHES="$ROOT/surgery/patches"
REF=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --upstream-ref) REF="$2"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 64 ;;
  esac
done
[[ -n "$REF" ]] || REF="$(git -C "$UPSTREAM" rev-parse HEAD)"

mkdir -p "$ROOT/build"
: > "$REPORT"
log() { echo "$*" | tee -a "$REPORT"; }

# Build caches survive a re-assemble so rebuilds stay incremental.
CACHE="$ROOT/build/.cache"
KEEP=(target frontend/node_modules)
mkdir -p "$CACHE"
for k in "${KEEP[@]}"; do
  if [[ -d "$WORK/$k" ]]; then
    rm -rf "$CACHE/${k//\//_}"
    mv "$WORK/$k" "$CACHE/${k//\//_}"
  fi
done

# 1. Fresh export of upstream at REF (no .git from upstream).
rm -rf "$WORK"
mkdir -p "$WORK"
git -C "$UPSTREAM" archive --format=tar "$REF" | tar -x -C "$WORK"
log "upstream: $(git -C "$UPSTREAM" describe --tags --always "$REF") ($(git -C "$UPSTREAM" rev-parse --short "$REF"))"

# A throwaway repo so patches can use 3-way merges when context moved a little.
git -C "$WORK" init -q
git -C "$WORK" -c user.name=assemble -c user.email=assemble@localhost add -A
git -C "$WORK" -c user.name=assemble -c user.email=assemble@localhost commit -qm "upstream $REF"

# 2. Apply our patches in order. Any failure stops the build.
failed=0
shopt -s nullglob
for p in "$PATCHES"/*.patch; do
  if git -C "$WORK" apply --3way --whitespace=nowarn "$p" 2>>"$REPORT"; then
    log "patch ok:     $(basename "$p")"
  else
    log "patch FAILED: $(basename "$p")"
    failed=1
  fi
done
if [[ $failed -ne 0 ]]; then
  log "One or more patches no longer apply to this upstream version."
  exit 2
fi

# 3. Copy our crates and frontend into the work tree.
mkdir -p "$WORK/surgery"
cp -R "$ROOT/surgery/crates" "$WORK/surgery/crates"
# Our React code goes inside ArtCraft's frontend tree so it resolves the same
# node_modules. frontend/surgery/ is outside the npm workspace globs on purpose.
mkdir -p "$WORK/frontend/surgery"
cp -R "$ROOT/surgery/frontend/." "$WORK/frontend/surgery/"
# Android identity (name, package id, min SDK). Tauri merges this file over
# tauri.conf.json only when building for Android, so no patch is needed.
# The Android Content Security Policy is upstream's current policy minus the
# analytics, session-recording and remote-font hosts, built fresh on every
# assemble so it follows upstream changes.
python3 - "$WORK/crates/desktop/artcraft/tauri.conf.json" \
  "$ROOT/surgery/artcraft-android/tauri.android.conf.json" \
  "$WORK/crates/desktop/artcraft/tauri.android.conf.json" <<'PY'
import json, sys
upstream, ours, out = sys.argv[1:4]
BLOCKED = ("google-analytics.com", "googletagmanager.com", "clarity.ms",
           "fonts.googleapis.com", "fonts.gstatic.com")
csp = json.load(open(upstream))["app"]["security"]["csp"]
clean = {k: [v for v in vals if not any(b in v for b in BLOCKED)] for k, vals in csp.items()}
conf = json.load(open(ours))
conf.setdefault("app", {}).setdefault("security", {})["csp"] = clean
json.dump(conf, open(out, "w"), indent=2)
PY
log "android config written (CSP without tracker hosts)"
# Gradle calls `npm run tauri` in the Tauri crate, so the CLI is pinned there.
cp "$ROOT/surgery/artcraft-android/package.json" "$ROOT/surgery/artcraft-android/package-lock.json" \
  "$WORK/crates/desktop/artcraft/"
# The generated Android project (from `tauri android init`) lives with our code.
if [[ -d "$ROOT/surgery/artcraft-android/gen" ]]; then
  mkdir -p "$WORK/crates/desktop/artcraft/gen"
  cp -R "$ROOT/surgery/artcraft-android/gen" "$WORK/crates/desktop/artcraft/gen/android"
fi
rm -rf "$WORK/surgery/crates"/*/target

for k in "${KEEP[@]}"; do
  if [[ -d "$CACHE/${k//\//_}" ]]; then
    mkdir -p "$(dirname "$WORK/$k")"
    mv "$CACHE/${k//\//_}" "$WORK/$k"
  fi
done
log "overlay copied"
log "work tree ready: $WORK"
