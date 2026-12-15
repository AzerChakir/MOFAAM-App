#!/usr/bin/env bash
# Builds the MOFAAM .deb: daemon, CLI, list updater, systemd units and the
# Flutter app. Run from anywhere; the package lands in dist/ at the repo root.
#
# Needs: cargo, flutter (Linux desktop deps), dpkg-deb.
# Usage: platforms/linux/build-deb.sh [--version X.Y.Z] [--skip-build]
#   --version     package version (default: .release-please-manifest.json)
#   --skip-build  reuse target/release and app/build (faster when testing)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/platforms/linux"
VERSION=""
BUILD=1

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="$2"; shift 2 ;;
    --skip-build) BUILD=0; shift ;;
    -h|--help) sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [[ -z "$VERSION" ]]; then
  VERSION="$(sed -n 's/.*"\.": *"\([^"]*\)".*/\1/p' "$ROOT/.release-please-manifest.json")"
fi
[[ "$VERSION" =~ ^[0-9][0-9A-Za-z.+~-]*$ ]] || { echo "bad version: $VERSION" >&2; exit 2; }
ARCH="$(dpkg --print-architecture)"
case "$ARCH" in
  amd64) FLUTTER_ARCH=x64 ;;
  arm64) FLUTTER_ARCH=arm64 ;;
  *) echo "unsupported architecture: $ARCH" >&2; exit 2 ;;
esac

if [[ $BUILD == 1 ]]; then
  (cd "$ROOT" && cargo build --release --locked -p mofaamd -p mofaamctl)
  (cd "$ROOT/app" && flutter pub get && flutter build linux --release)
fi

TARGET="${CARGO_TARGET_DIR:-$ROOT/target}/release"
BUNDLE="$ROOT/app/build/linux/$FLUTTER_ARCH/release/bundle"
for f in "$TARGET/mofaamd" "$TARGET/mofaamctl" "$BUNDLE/mofaam"; do
  [[ -x "$f" ]] || { echo "missing build output: $f" >&2; exit 1; }
done

PKG="$(mktemp -d)"
chmod 755 "$PKG"
trap 'rm -rf "$PKG"' EXIT

# Binaries
install -Dm755 "$TARGET/mofaamd" "$PKG/usr/bin/mofaamd"
install -Dm755 "$TARGET/mofaamctl" "$PKG/usr/bin/mofaamctl"
install -Dm755 "$HERE/mofaam-update-lists" "$PKG/usr/bin/mofaam-update-lists"

# Flutter app: the bundle stays together; /usr/bin/mofaam points into it.
mkdir -p "$PKG/usr/lib/mofaam"
cp -a "$BUNDLE" "$PKG/usr/lib/mofaam/app"
ln -s ../lib/mofaam/app/mofaam "$PKG/usr/bin/mofaam"
install -Dm644 "$HERE/debian/mofaam.desktop" "$PKG/usr/share/applications/mofaam.desktop"
install -Dm644 "$HERE/debian/mofaam.svg" "$PKG/usr/share/icons/hicolor/scalable/apps/mofaam.svg"

# systemd units
for u in mofaamd.service mofaam-update-lists.service mofaam-update-lists.timer; do
  install -Dm644 "$HERE/systemd/$u" "$PKG/lib/systemd/system/$u"
done

# Package metadata and scripts
mkdir -p "$PKG/DEBIAN"
for s in postinst prerm postrm; do
  install -m755 "$HERE/debian/$s" "$PKG/DEBIAN/$s"
done
SIZE="$(du -sk --exclude=DEBIAN "$PKG" | cut -f1)"
sed -e "s/@VERSION@/$VERSION/" -e "s/@ARCH@/$ARCH/" -e "s/@SIZE@/$SIZE/" \
  "$HERE/debian/control.in" > "$PKG/DEBIAN/control"

mkdir -p "$ROOT/dist"
OUT="$ROOT/dist/mofaam_${VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group -Zxz --build "$PKG" "$OUT" >/dev/null
echo "$OUT"
