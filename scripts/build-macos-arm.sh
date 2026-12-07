#!/usr/bin/env bash
# Build a native Apple Silicon (aarch64-apple-darwin) ztvrui single binary:
# frontend build -> embed into backend/dist -> cargo release build.
#
# Usage: scripts/build-macos-arm.sh [--src DIR] [--out DIR] [--package] [--version STR]
#
#   --src DIR      Source tree to build (default: this repository).
#   --out DIR      Output directory (default: <repo>/build/macos-arm64).
#   --package      Also create ztvrui-macos-arm64.tar.gz and its .sha256 in --out.
#   --version STR  Version string written to VERSION in the package.
#
# Requirements: macOS on Apple Silicon, Node.js + pnpm, Rust (rustup recommended).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$SCRIPT_DIR/.." && pwd)"
SRC="$REPO"
OUT="$REPO/build/macos-arm64"
PACKAGE=0
VERSION=""
TARGET="aarch64-apple-darwin"
PKG_NAME="ztvrui-macos-arm64"

while [ $# -gt 0 ]; do
  case "$1" in
    --src) SRC="$(cd "${2:?--src needs a directory}" && pwd)"; shift 2 ;;
    --out) OUT="${2:?--out needs a directory}"; shift 2 ;;
    --package) PACKAGE=1; shift ;;
    --version) VERSION="${2:?--version needs a value}"; shift 2 ;;
    -h | --help) sed -n '2,13p' "$0"; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

log() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = "Darwin" ] || die "this script must run on macOS"
if [ "$(uname -m)" != "arm64" ]; then
  if [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = "1" ]; then
    die "running under Rosetta; open a native arm64 terminal"
  fi
  echo "warning: host is $(uname -m); cross-compiling for $TARGET" >&2
fi

for tool in node pnpm cargo; do
  command -v "$tool" >/dev/null 2>&1 || die "'$tool' not found in PATH"
done
if command -v rustup >/dev/null 2>&1; then
  grep -qx "$TARGET" <<<"$(rustup target list --installed)" || rustup target add "$TARGET"
fi

[ -f "$SRC/backend/Cargo.toml" ] && [ -f "$SRC/frontend/package.json" ] ||
  die "$SRC does not look like a ztvrui source tree"

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"

log "Building frontend"
(
  cd "$SRC/frontend"
  pnpm install --frozen-lockfile
  pnpm run build
)

# backend/dist is a CI scratch directory tracked upstream; restore it afterwards
# so local builds leave the git tree clean.
restore_dist() {
  if git -C "$SRC" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    rm -rf "$SRC/backend/dist"
    git -C "$SRC" checkout --quiet -- backend/dist 2>/dev/null || mkdir -p "$SRC/backend/dist"
  fi
}
trap restore_dist EXIT

log "Embedding frontend into backend/dist"
rm -rf "$SRC/backend/dist"
cp -R "$SRC/frontend/dist" "$SRC/backend/dist"
# include_dir! does not track file changes on stable Rust; force re-embedding.
touch "$SRC/backend/src/handlers/static_files.rs"

log "Building backend (release, $TARGET, macOS >= $MACOSX_DEPLOYMENT_TARGET)"
cargo build --release --locked --target "$TARGET" --manifest-path "$SRC/backend/Cargo.toml"

TARGET_DIR="$(
  cargo metadata --format-version 1 --no-deps --manifest-path "$SRC/backend/Cargo.toml" |
    node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).target_directory))'
)"
BIN="$TARGET_DIR/$TARGET/release/backend"
[ -x "$BIN" ] || die "binary not found at $BIN"

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
cp "$BIN" "$OUT/ztvrui"

ARCHS="$(lipo -archs "$OUT/ztvrui")"
[ "$ARCHS" = "arm64" ] || die "unexpected architecture: $ARCHS"
"$OUT/ztvrui" --help >/dev/null || die "built binary failed to start"
log "Binary: $OUT/ztvrui ($ARCHS, $(du -h "$OUT/ztvrui" | cut -f1))"

if [ "$PACKAGE" -eq 1 ]; then
  log "Packaging $PKG_NAME.tar.gz"
  STAGE="$(mktemp -d)"
  mkdir "$STAGE/$PKG_NAME"
  cp "$OUT/ztvrui" "$STAGE/$PKG_NAME/"
  for f in README_MACOS.md LICENSE example.config.json; do
    if [ -f "$REPO/$f" ]; then
      cp "$REPO/$f" "$STAGE/$PKG_NAME/"
    elif [ -f "$SRC/$f" ]; then
      cp "$SRC/$f" "$STAGE/$PKG_NAME/"
    fi
  done
  {
    echo "Version: ${VERSION:-$(git -C "$SRC" describe --tags --always 2>/dev/null || echo unknown)}"
    echo "Source commit: $(git -C "$SRC" rev-parse HEAD 2>/dev/null || echo unknown)"
    echo "Target: $TARGET (macOS >= $MACOSX_DEPLOYMENT_TARGET)"
    echo "Build date: $(date -u '+%Y-%m-%dT%H:%M:%SZ')"
  } >"$STAGE/$PKG_NAME/VERSION"

  tar -C "$STAGE" -czf "$OUT/$PKG_NAME.tar.gz" "$PKG_NAME"
  (cd "$OUT" && shasum -a 256 "$PKG_NAME.tar.gz" >"$PKG_NAME.tar.gz.sha256")
  rm -rf "$STAGE"
  log "Package: $OUT/$PKG_NAME.tar.gz"
  cat "$OUT/$PKG_NAME.tar.gz.sha256"
fi
