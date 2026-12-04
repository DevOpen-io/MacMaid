#!/bin/sh
# Validate a Homebrew tap checkout before it is pushed.
#
# Usage: validate-homebrew-tap.sh <tap-directory>
#
# Homebrew rejects a whole tap when any one file in it fails to load, so the complete tap
# directory is validated, not only the MacMaid cask. The directory is copied into a temporary
# local tap and checked with:
#
#   brew readall --os=all --arch=all   every formula/cask loads on every OS and architecture
#   brew style                         Homebrew RuboCop rules
#   brew audit --os=all --arch=all     offline formula/cask audit
#
# `brew readall` skips an untrusted tap and still exits 0, so the temporary tap is trusted in an
# isolated XDG_CONFIG_HOME (the user's own trust list is untouched). A negative control runs
# first: a tap holding a known-invalid formula must fail readall. If it does not, this Homebrew
# is not actually loading tap files and the validation fails closed.
set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }
info() { printf '%s\n' "$*"; }

[ "$#" -eq 1 ] || fail "Usage: $0 <tap-directory>"
SRC=$1
[ -d "$SRC" ] || fail "Tap directory not found: $SRC"
command -v brew >/dev/null 2>&1 || fail "Homebrew is required to validate the tap."

if ! find "$SRC/Casks" "$SRC/Formula" -name '*.rb' -type f 2>/dev/null | grep -q .; then
  fail "No formula or cask files found in $SRC; refusing to validate an empty tap."
fi

TAPS_DIR="$(brew --repository)/Library/Taps"
OWNER=macmaid-validate
CANDIDATE=candidate$$
CONTROL=control$$
WORK=$(mktemp -d "${TMPDIR:-/tmp}/macmaid-tap-validate.XXXXXX")

cleanup() {
  rm -rf "$TAPS_DIR/$OWNER/homebrew-$CANDIDATE" "$TAPS_DIR/$OWNER/homebrew-$CONTROL" "$WORK"
  rmdir "$TAPS_DIR/$OWNER" 2>/dev/null || true
}
trap cleanup EXIT
trap 'exit 1' INT TERM

export HOMEBREW_NO_AUTO_UPDATE=1
export HOMEBREW_NO_ANALYTICS=1
export HOMEBREW_NO_ENV_HINTS=1
export HOMEBREW_NO_INSTALL_CLEANUP=1
export XDG_CONFIG_HOME="$WORK/config"
mkdir -p "$XDG_CONFIG_HOME"

brew --version | head -n 1

install_tap() {
  dest="$TAPS_DIR/$OWNER/homebrew-$1"
  [ ! -e "$dest" ] || fail "Temporary tap already exists: $dest"
  mkdir -p "$dest"
  (cd "$2" && tar --exclude=.git -cf - .) | (cd "$dest" && tar -xf -)
  if brew trust --help >/dev/null 2>&1; then
    brew trust --tap "$OWNER/$1" >/dev/null
  fi
}

# Prints readall output and returns 0 only when every item loaded. A skipped (untrusted) tap
# counts as a failure to load.
readall() {
  log="$WORK/readall-$1.log"
  status=0
  brew readall --os=all --arch=all "$OWNER/$1" >"$log" 2>&1 || status=$?
  cat "$log"
  if grep -Eqi 'not trusted|skipping' "$log"; then
    return 3
  fi
  return "$status"
}

info "Negative control: a tap with an invalid formula must be rejected..."
mkdir -p "$WORK/control/Formula"
cat >"$WORK/control/Formula/macmaid-control.rb" <<'RUBY'
class MacmaidControl < Formula
  desc "Negative control for MacMaid tap validation"
  homepage "https://example.com/macmaid-control"
  url "https://example.com/macmaid-control-1.0.0.tar.gz"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  depends_on macos: ">= :ventura"

  def install
    bin.install "macmaid-control"
  end
end
RUBY
install_tap "$CONTROL" "$WORK/control"
control_status=0
readall "$CONTROL" >/dev/null || control_status=$?
case "$control_status" in
  0) fail "Negative control loaded cleanly: this Homebrew does not reject invalid tap files." ;;
  3) fail "Negative control was skipped as untrusted: this Homebrew is not loading tap files." ;;
  *) info "Negative control rejected as expected." ;;
esac

info "Validating $SRC as $OWNER/$CANDIDATE..."
install_tap "$CANDIDATE" "$SRC"

info "brew readall --os=all --arch=all"
readall "$CANDIDATE" || fail "brew readall failed: the tap does not load on every OS/architecture."

info "brew style"
brew style "$OWNER/$CANDIDATE" || fail "brew style failed."

info "brew audit --os=all --arch=all"
brew audit --os=all --arch=all --tap="$OWNER/$CANDIDATE" || fail "brew audit failed."

info "Homebrew tap validation passed."
