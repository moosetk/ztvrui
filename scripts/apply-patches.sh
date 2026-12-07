#!/usr/bin/env bash
# Apply patches/*.patch, in order, on top of a clean upstream checkout.
#
# Usage: scripts/apply-patches.sh <upstream-git-dir> [patch-dir]
#
# Each patch is pre-checked with `git apply --check` and then applied with
# `git am`, so every patch becomes its own commit. When the strict check fails
# a 3-way merge is attempted; if that also fails the script stops, prints the
# conflicting files and exits with status 1.
#
# Environment:
#   PATCH_REPORT  Optional file that receives a Markdown summary (used by CI).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TARGET="${1:?usage: apply-patches.sh <upstream-git-dir> [patch-dir]}"
PATCH_DIR="${2:-$SCRIPT_DIR/../patches}"
PATCH_DIR="$(cd "$PATCH_DIR" && pwd)"
REPORT="${PATCH_REPORT:-}"

export GIT_COMMITTER_NAME="${GIT_COMMITTER_NAME:-ztvrui-patch-bot}"
export GIT_COMMITTER_EMAIL="${GIT_COMMITTER_EMAIL:-ztvrui-patch-bot@users.noreply.github.com}"

report() { [ -n "$REPORT" ] && printf '%s\n' "$*" >>"$REPORT" || true; }

shopt -s nullglob
patches=("$PATCH_DIR"/*.patch)
if [ ${#patches[@]} -eq 0 ]; then
  echo "No patches found in $PATCH_DIR" >&2
  exit 1
fi

cd "$TARGET"
if [ -n "$(git status --porcelain)" ]; then
  echo "Target $TARGET has uncommitted changes; refusing to apply patches." >&2
  exit 1
fi

report "| Patch | Result |"
report "| --- | --- |"

applied=0
fuzzy=0
for patch in "${patches[@]}"; do
  name="$(basename "$patch")"
  err="$(mktemp)"

  if git apply --check "$patch" 2>"$err"; then
    git am --quiet --keep-cr "$patch"
    echo "  [ok]     $name"
    report "| \`$name\` | ✅ clean |"
    applied=$((applied + 1))
    rm -f "$err"
    continue
  fi

  if git am --quiet --keep-cr --3way "$patch" >/dev/null 2>>"$err"; then
    echo "  [3-way]  $name (context drifted; run scripts/export-patches.sh to refresh)"
    report "| \`$name\` | ⚠️ applied with 3-way merge |"
    applied=$((applied + 1))
    fuzzy=$((fuzzy + 1))
    rm -f "$err"
    continue
  fi

  conflicted="$(
    {
      git diff --name-only --diff-filter=U 2>/dev/null || true
      sed -n \
        -e 's/^error: patch failed: \(.*\):[0-9][0-9]*$/\1/p' \
        -e 's/^error: \(.*\): does not exist in index$/\1/p' \
        -e 's/^error: \(.*\): already exists in index$/\1/p' \
        -e 's/^error: \(.*\): already exists in working directory$/\1/p' \
        -e 's/^error: \(.*\): patch does not apply$/\1/p' \
        "$err"
    } | sort -u
  )"
  git am --abort >/dev/null 2>&1 || true

  echo "  [FAIL]   $name" >&2
  echo "Conflicting files:" >&2
  printf '%s\n' "${conflicted:-(unknown)}" | sed 's/^/    /' >&2
  echo "git output:" >&2
  sed 's/^/    /' "$err" | head -n 40 >&2

  report "| \`$name\` | ❌ conflict |"
  report ""
  report "**Failed patch:** \`$name\`"
  report ""
  report "**Conflicting files:**"
  report ""
  if [ -n "$conflicted" ]; then
    while IFS= read -r f; do report "- \`$f\`"; done <<<"$conflicted"
  else
    report "- (could not determine)"
  fi
  report ""
  report "<details><summary>git apply / git am output</summary>"
  report ""
  report '```'
  report "$(head -n 60 "$err")"
  report '```'
  report ""
  report "</details>"
  rm -f "$err"
  exit 1
done

echo "Applied $applied/${#patches[@]} patches ($fuzzy needed a 3-way merge)."
