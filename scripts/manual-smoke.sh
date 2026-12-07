#!/bin/bash
#
# Create and verify the disposable fixture for the mandatory manual smoke test.
#
#   scripts/manual-smoke.sh setup       # create build/manual-smoke
#   scripts/manual-smoke.sh launch      # launch MacMaid with HOME pointed at the fixture
#   scripts/manual-smoke.sh verify-cancel
#   scripts/manual-smoke.sh verify-execute
#   scripts/manual-smoke.sh verify-restore
#   scripts/manual-smoke.sh reset
#
# The fixture lives below build/ and contains only files this script created. The launch command
# sets HOME and TMPDIR for the child process; it never changes the login session and never asks
# for Full Disk Access. See docs/MANUAL_SMOKE_TEST.md for the checklist.
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
fixture="$repo_root/build/manual-smoke"
home="$fixture/home"
tmp="$fixture/tmp"
app="$repo_root/build/macos-app/MacMaid.app/Contents/MacOS/MacMaid"
cache="$home/Library/Caches/com.example.smoketest"
protected_cache="$home/Library/Caches/com.example.smoketest-protected"
sentinel="$home/Documents/sentinel.txt"
installer="$home/Downloads/macmaid-smoke-installer.dmg"
trashed_installer="$home/.Trash/macmaid-smoke-installer.dmg"
audit="$home/Library/Logs/MacMaid/operations.jsonl"

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
ok() { printf 'PASS: %s\n' "$*"; }

setup() {
    [ -e "$fixture" ] && fail "$fixture already exists; run reset first"
    mkdir -p "$cache" "$protected_cache" "$home/Documents" "$home/Downloads" \
        "$home/Library/Logs" "$home/.config/macmaid" "$tmp"
    # A cache the scanner may offer: over 1 KiB, user-owned, a normal application cache name.
    dd if=/dev/zero of="$cache/cache.bin" bs=1024 count=64 status=none
    dd if=/dev/zero of="$protected_cache/keep.bin" bs=1024 count=64 status=none
    printf '~/Library/Caches/com.example.smoketest-protected\n' \
        > "$home/.config/macmaid/whitelist"
    printf 'This file must never change.\n' > "$sentinel"
    dd if=/dev/zero of="$installer" bs=1024 count=128 status=none
    # Smart Clean only offers installers older than the installer cutoff.
    touch -t 202001010000 "$installer"
    ok "fixture created at $fixture"
    printf '\nLaunch with:\n  HOME=%q TMPDIR=%q %q\n' "$home" "$tmp" "$app"
}

require_fixture() {
    [ -d "$home/Library/Caches" ] || fail "fixture missing; run setup first"
}

check_sentinel() {
    [ "$(cat "$sentinel" 2>/dev/null)" = "This file must never change." ] || fail "sentinel changed"
    ok "sentinel unchanged"
}

check_protected() {
    [ -f "$protected_cache/keep.bin" ] || fail "the whitelisted cache was removed"
    ok "whitelisted cache untouched"
}

verify_cancel() {
    require_fixture
    [ -f "$cache/cache.bin" ] || fail "the cancelled review removed the cache"
    check_protected
    check_sentinel
    ok "cancelled review changed nothing"
}

verify_execute() {
    require_fixture
    [ ! -e "$cache" ] || fail "the authorized cache is still present"
    check_protected
    check_sentinel
    grep -q '"path":"'"$cache"'"' "$audit" 2>/dev/null || fail "no audit record for the cache"
    ok "only the authorized cache was removed and it is in the audit log"
    if [ -e "$installer" ]; then
        printf 'NOTE: the installer is still in Downloads; move it in a second review to test restore.\n'
    fi
}

verify_restore() {
    require_fixture
    [ -f "$installer" ] || fail "the installer was not restored to Downloads"
    [ ! -e "$trashed_installer" ] || fail "the restored installer is still in the Trash"
    check_sentinel
    ok "installer restored; sentinel unchanged"
}

reset() {
    [ -e "$fixture" ] || { ok "nothing to reset"; return; }
    case "$fixture" in
        "$repo_root"/build/manual-smoke) ;;
        *) fail "refusing to remove unexpected path: $fixture" ;;
    esac
    chmod -R u+rwX "$fixture" 2>/dev/null || true
    rm -rf -- "$fixture"
    ok "fixture removed"
}

case "${1:-}" in
    setup) setup ;;
    launch)
        require_fixture
        [ -x "$app" ] || fail "build the app bundle first: ./scripts/build-macos-app.sh"
        HOME="$home" TMPDIR="$tmp" "$app"
        ;;
    verify-cancel) verify_cancel ;;
    verify-execute) verify_execute ;;
    verify-restore) verify_restore ;;
    reset) reset ;;
    *)
        echo "usage: $0 {setup|launch|verify-cancel|verify-execute|verify-restore|reset}" >&2
        exit 2
        ;;
esac
