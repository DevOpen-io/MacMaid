#!/bin/sh
set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }
info() { printf '%s\n' "$*"; }

[ "$(uname -s)" = "Darwin" ] || fail "macOS app build requires macOS."

SCRIPT_DIR=$(dirname "$0")
ROOT=$(CDPATH= cd "$SCRIPT_DIR/.." 2>/dev/null && pwd -P) || fail "Could not resolve project root."
cd "$ROOT"

MACOS_DEPLOYMENT_TARGET=${MACOS_DEPLOYMENT_TARGET:-13.0}
APP_NAME=${APP_NAME:-MacMaid}
VERSION=${VERSION:-$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)}

BUILD_DIR=${BUILD_DIR:-$ROOT/build/macos-app}
APP_ROOT=${APP_ROOT:-$BUILD_DIR/$APP_NAME.app}
APP_MACOS=$APP_ROOT/Contents/MacOS
APP_RESOURCES=$APP_ROOT/Contents/Resources
LOGO_PNG=$ROOT/assets/MacMaid-Logo.png
ICONSET=$BUILD_DIR/MacMaid.iconset
ICON_FILE=MacMaid.icns

# BUILD_ARCH selects the executable's architectures:
#   native     host architecture only (default; fastest for local development)
#   arm64      Apple Silicon slice
#   x86_64     Intel slice
#   universal  arm64 + x86_64 merged with lipo (release DMG and Homebrew cask)
BUILD_ARCH=${BUILD_ARCH:-native}

# rustc and every cc-built dependency read MACOSX_DEPLOYMENT_TARGET. It sets the Mach-O
# LC_BUILD_VERSION minos that macOS enforces at launch, so it must match LSMinimumSystemVersion.
MACOSX_DEPLOYMENT_TARGET=$MACOS_DEPLOYMENT_TARGET
export MACOSX_DEPLOYMENT_TARGET

rust_target() {
  case "$1" in
    arm64) printf '%s\n' aarch64-apple-darwin ;;
    x86_64) printf '%s\n' x86_64-apple-darwin ;;
    *) fail "Unsupported slice architecture: $1" ;;
  esac
}

# Builds one slice and prints the path of its executable (build output goes to stderr).
build_slice() {
  target=$(rust_target "$1")
  info "Building $1 slice ($target, macOS $MACOSX_DEPLOYMENT_TARGET)..." >&2
  cargo build --release -p macmaid-gui --target "$target" >&2
  slice="$ROOT/target/$target/release/macmaid-gui"
  [ -f "$slice" ] || fail "Rust GUI binary not found at $slice"
  printf '%s\n' "$slice"
}

# Fails unless every expected slice is present and targets exactly MACOSX_DEPLOYMENT_TARGET.
# A newer minos would make macOS refuse to launch the app on the oldest supported release.
verify_executable() {
  executable=$1
  shift
  archs=$(lipo -archs "$executable") || fail "Could not read architectures of $executable"
  for arch in "$@"; do
    case " $archs " in
      *" $arch "*) ;;
      *) fail "Executable is missing the $arch slice (found: $archs)" ;;
    esac
    minos=$(vtool -arch "$arch" -show-build "$executable" | awk '$1 == "minos" {print $2; exit}')
    [ "$minos" = "$MACOSX_DEPLOYMENT_TARGET" ] ||
      fail "$arch slice targets macOS ${minos:-unknown}, expected $MACOSX_DEPLOYMENT_TARGET"
    info "Verified $arch slice: minos $minos"
  done
}

info "Building MacMaid desktop application ($VERSION, $BUILD_ARCH)..."
mkdir -p "$BUILD_DIR"
case "$BUILD_ARCH" in
  native)
    cargo build --release -p macmaid-gui
    GUI_SRC="$ROOT/target/release/macmaid-gui"
    EXPECTED_ARCHS=$(uname -m)
    ;;
  arm64 | x86_64)
    GUI_SRC=$(build_slice "$BUILD_ARCH")
    EXPECTED_ARCHS=$BUILD_ARCH
    ;;
  universal)
    ARM64_SLICE=$(build_slice arm64)
    X86_64_SLICE=$(build_slice x86_64)
    GUI_SRC="$BUILD_DIR/macmaid-gui-universal"
    rm -f "$GUI_SRC"
    lipo -create "$ARM64_SLICE" "$X86_64_SLICE" -output "$GUI_SRC"
    EXPECTED_ARCHS="arm64 x86_64"
    ;;
  *)
    fail "BUILD_ARCH must be native, arm64, x86_64 or universal (got: $BUILD_ARCH)"
    ;;
esac
[ -f "$GUI_SRC" ] || fail "Rust GUI binary not found at $GUI_SRC"

rm -rf "$APP_ROOT" "$BUILD_DIR/cli"
mkdir -p "$APP_MACOS" "$APP_RESOURCES"

info "Staging native Rust macOS desktop application..."
cp "$GUI_SRC" "$APP_MACOS/$APP_NAME"
chmod 755 "$APP_MACOS/$APP_NAME"
if command -v strip >/dev/null 2>&1; then
  strip "$APP_MACOS/$APP_NAME" || fail "strip failed for $APP_MACOS/$APP_NAME"
fi
# EXPECTED_ARCHS is a space-separated list of architecture names; word splitting is intended.
# shellcheck disable=SC2086
verify_executable "$APP_MACOS/$APP_NAME" $EXPECTED_ARCHS

if [ -f "$LOGO_PNG" ]; then
  cp "$LOGO_PNG" "$APP_RESOURCES/MacMaid-Logo.png"
  if command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
    rm -rf "$ICONSET"
    mkdir -p "$ICONSET"
    sips -z 16 16 "$LOGO_PNG" --out "$ICONSET/icon_16x16.png" >/dev/null
    sips -z 32 32 "$LOGO_PNG" --out "$ICONSET/icon_16x16@2x.png" >/dev/null
    sips -z 32 32 "$LOGO_PNG" --out "$ICONSET/icon_32x32.png" >/dev/null
    sips -z 64 64 "$LOGO_PNG" --out "$ICONSET/icon_32x32@2x.png" >/dev/null
    sips -z 128 128 "$LOGO_PNG" --out "$ICONSET/icon_128x128.png" >/dev/null
    sips -z 256 256 "$LOGO_PNG" --out "$ICONSET/icon_128x128@2x.png" >/dev/null
    sips -z 256 256 "$LOGO_PNG" --out "$ICONSET/icon_256x256.png" >/dev/null
    sips -z 512 512 "$LOGO_PNG" --out "$ICONSET/icon_256x256@2x.png" >/dev/null
    sips -z 512 512 "$LOGO_PNG" --out "$ICONSET/icon_512x512.png" >/dev/null
    sips -z 1024 1024 "$LOGO_PNG" --out "$ICONSET/icon_512x512@2x.png" >/dev/null
    iconutil -c icns "$ICONSET" -o "$APP_RESOURCES/$ICON_FILE"
    rm -rf "$ICONSET"
  fi
fi

cat > "$APP_ROOT/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>$APP_NAME</string>
  <key>CFBundleIdentifier</key><string>io.devopen.macmaid</string>
  <key>CFBundleName</key><string>$APP_NAME</string>
  <key>CFBundleDisplayName</key><string>$APP_NAME</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>$ICON_FILE</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>LSMinimumSystemVersion</key><string>${MACOS_DEPLOYMENT_TARGET}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSDesktopFolderUsageDescription</key><string>MacMaid scans Desktop only for the cleanup categories you review.</string>
  <key>NSDocumentsFolderUsageDescription</key><string>MacMaid scans Documents only for duplicate and large-file review.</string>
  <key>NSDownloadsFolderUsageDescription</key><string>MacMaid scans Downloads for installers, incomplete downloads and duplicate review.</string>
</dict>
</plist>
PLIST

# Sign last: lipo and strip above both rewrite the executable and would invalidate a signature.
# Apple Silicon refuses to run an unsigned arm64 slice, so a signing failure is fatal.
codesign --force --deep --sign - "$APP_ROOT" || fail "Ad-hoc codesign failed for $APP_ROOT"
codesign --verify --strict "$APP_ROOT" || fail "Code signature verification failed for $APP_ROOT"

touch "$APP_ROOT"
info "Built native macOS application at $APP_ROOT"
