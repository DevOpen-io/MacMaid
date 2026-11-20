#!/bin/sh
set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }
info() { printf '%s\n' "$*"; }

[ "$(uname -s)" = "Darwin" ] || fail "prod-install supports macOS only."
[ "$(id -u)" -ne 0 ] || fail "Do not run prod-install with sudo/root."

SCRIPT_DIR=$(dirname "$0")
ROOT=$(CDPATH= cd "$SCRIPT_DIR/.." 2>/dev/null && pwd -P) || fail "Could not resolve project root."
cd "$ROOT"

APP_NAME=${APP_NAME:-MacMaid}
INSTALL_APP_DIR=${INSTALL_APP_DIR:-$HOME/Applications}

if command -v xattr >/dev/null 2>&1; then
  xattr -dr com.apple.quarantine "$ROOT" >/dev/null 2>&1 || true
fi

info "Building native MacMaid desktop application..."
./scripts/build-macos-app.sh

BUILD_APP="$ROOT/build/macos-app/MacMaid.app"
[ -d "$BUILD_APP" ] || fail "Native application bundle not found at $BUILD_APP"

mkdir -p "$INSTALL_APP_DIR"
APP_DEST="$INSTALL_APP_DIR/$APP_NAME.app"
info "Installing native macOS application to $APP_DEST..."
rm -rf "$APP_DEST"
cp -R "$BUILD_APP" "$APP_DEST"

if command -v xattr >/dev/null 2>&1; then
  xattr -dr com.apple.quarantine "$APP_DEST" >/dev/null 2>&1 || true
fi

[ -x "$APP_DEST/Contents/MacOS/$APP_NAME" ] || fail "Installed application executable is missing."

info "Production install complete: $APP_DEST"
info "Launch with: open '$APP_DEST'"
