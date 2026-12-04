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

printf '%s\n' "$VERSION" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' ||
  fail "Version must be MAJOR.MINOR.PATCH: $VERSION"
printf '%s\n' "$DMG_SHA256" | grep -Eq '^[0-9a-f]{64}$' ||
  fail "DMG SHA-256 must be 64 lowercase hex characters."
printf '%s\n' "$REPOSITORY" | grep -Eq '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$' ||
  fail "Repository must be owner/name: $REPOSITORY"

cat <<RUBY
cask "macmaid" do
  version "$VERSION"
  sha256 "$DMG_SHA256"

  url "https://github.com/$REPOSITORY/releases/download/v#{version}/MacMaid-#{version}-universal.dmg"
  name "MacMaid"
  desc "Safe cleanup, disk analysis and application removal"
  homepage "https://github.com/$REPOSITORY"

  depends_on macos: :ventura

  app "MacMaid.app"

  zap trash: [
    "~/.config/macmaid",
    "~/Library/Logs/MacMaid",
  ]
end
RUBY
