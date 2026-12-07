#!/bin/sh
# Print the MacMaid Homebrew cask for a published release.
#
# Usage: generate-homebrew-cask.sh <version> <dmg-sha256> <owner/repository>
#
# The release DMG is a universal (arm64 + x86_64) build, so the cask carries no architecture
# restriction. The URL interpolates #{version} so `brew audit` treats it as versioned.
set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }

[ "$#" -eq 3 ] || fail "Usage: $0 <version> <dmg-sha256> <owner/repository>"
VERSION=$1
DMG_SHA256=$2
REPOSITORY=$3

# grep matches line by line, so a value with an embedded newline could pass on its first line and
# inject the rest into the cask; reject any newline before the pattern check.
require_match() {
  case $1 in
    *'
'*) fail "$3" ;;
  esac
  printf '%s\n' "$1" | grep -Eq "$2" || fail "$3"
}

require_match "$VERSION" '^[0-9]+\.[0-9]+\.[0-9]+$' "Version must be MAJOR.MINOR.PATCH."
require_match "$DMG_SHA256" '^[0-9a-f]{64}$' "DMG SHA-256 must be 64 lowercase hex characters."
require_match "$REPOSITORY" '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$' "Repository must be owner/name."

printf '%s\n' \
  'cask "macmaid" do' \
  "  version \"$VERSION\"" \
  "  sha256 \"$DMG_SHA256\"" \
  '' \
  "  url \"https://github.com/$REPOSITORY/releases/download/v#{version}/MacMaid-#{version}-universal.dmg\"" \
  '  name "MacMaid"' \
  '  desc "Safe cleanup, disk analysis and application removal"' \
  "  homepage \"https://github.com/$REPOSITORY\"" \
  '' \
  '  depends_on macos: :ventura' \
  '' \
  '  app "MacMaid.app"' \
  '' \
  '  zap trash: [' \
  '    "~/.config/macmaid",' \
  '    "~/Library/Logs/MacMaid",' \
  '  ]' \
  'end'
