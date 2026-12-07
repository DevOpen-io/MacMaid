#!/bin/bash
#
# Create and verify the disposable fixture for the mandatory manual smoke test.
#
#   scripts/manual-smoke.sh setup       # create build/manual-smoke and its hash manifest
#   scripts/manual-smoke.sh launch      # launch MacMaid with HOME/TMPDIR pointed at the fixture
#   scripts/manual-smoke.sh verify-cancel
#   scripts/manual-smoke.sh verify-execute
#   scripts/manual-smoke.sh verify-trash
#   scripts/manual-smoke.sh verify-restore
#   scripts/manual-smoke.sh verify-all
#   scripts/manual-smoke.sh reset
#
# The fixture lives below build/ and contains only files this script created. The launch command
# sets HOME and TMPDIR for the child process; it never changes the login session and never asks
# for Full Disk Access. HOME/TMPDIR redirection is not a filesystem sandbox: the app still reads
# system metadata read-only and could in principle write elsewhere, so the checklist and hashes
# below verify the fixture. See docs/MANUAL_SMOKE_TEST.md.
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
manifest="$fixture/manifest.sha256"

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
ok() { printf 'PASS: %s\n' "$*"; }
sha() { shasum -a 256 "$1" | awk '{print $1}'; }

app_running() {
    pgrep -f 'MacMaid.app/Contents/MacOS/MacMaid|target/release/macmaid-gui' >/dev/null 2>&1
}

setup() {
    [ -e "$fixture" ] && fail "$fixture already exists; run reset first"
    case "$fixture" in
        "$repo_root"/build/manual-smoke) ;;
        *) fail "refusing unexpected fixture path: $fixture" ;;
    esac
    mkdir -p "$cache" "$protected_cache" "$home/Documents" "$home/Downloads" \
        "$home/Library/Logs" "$home/.config/macmaid" "$tmp"
    # A cache the scanner may offer: over 1 KiB, user-owned, a normal application cache name.
    dd if=/dev/zero of="$cache/cache.bin" bs=1024 count=64 status=none
    dd if=/dev/zero of="$protected_cache/keep.bin" bs=1024 count=64 status=none
    printf '~/Library/Caches/com.example.smoketest-protected\n' \
        > "$home/.config/macmaid/whitelist"
    printf 'This file must never change.\n' > "$sentinel"
    dd if=/dev/zero of="$installer" bs=1024 count=128 status=none
    touch -t 202001010000 "$installer"

    # No symlink may sit anywhere in the disposable tree: the fixture is not a place to test
    # following links, and the verifier refuses a link instead of reading through it.
    if find "$fixture" -type l | grep -q .; then
        fail "the freshly created fixture contains a symlink"
    fi
    {
        printf '%s  %s\n' "$(sha "$sentinel")" "$sentinel"
        printf '%s  %s\n' "$(sha "$protected_cache/keep.bin")" "$protected_cache/keep.bin"
        printf '%s  %s\n' "$(sha "$installer")" "$installer"
    } > "$manifest"
    ok "fixture created at $fixture"
    printf '\nLaunch with:\n  HOME=%q TMPDIR=%q %q\n' "$home" "$tmp" "$app"
}

require_fixture() {
    [ -d "$home/Library/Caches" ] || fail "fixture missing; run setup first"
    [ -f "$manifest" ] || fail "fixture manifest missing; run setup again"
    if find "$fixture" -type l | grep -q .; then
        fail "the fixture contains a symlink; refusing to verify through it"
    fi
}

check_hashes() {
    require_fixture
    # shasum -c reads the absolute paths, so the manifest cannot silently pass a different tree.
    shasum -a 256 -c "$manifest" >/dev/null 2>&1 || fail "a protected fixture file changed"
    ok "protected sentinel and whitelisted file hashes unchanged"
}

check_no_unexpected_documents() {
    local unexpected
    unexpected=$(find "$home/Documents" -mindepth 1 -maxdepth 1 \
        ! -name 'sentinel.txt' ! -name 'interrupted.txt' -print -quit)
    [ -z "$unexpected" ] || fail "unexpected item appeared in Documents: $unexpected"
}

verify_cancel() {
    require_fixture
    [ -f "$cache/cache.bin" ] || fail "the cancelled review removed the cache"
    check_hashes
    check_no_unexpected_documents
    ok "cancelled review changed nothing"
}

verify_execute() {
    require_fixture
    [ ! -e "$cache" ] || fail "the authorized cache is still present"
    check_hashes
    check_no_unexpected_documents
    grep -q '"path":"'"$cache"'"' "$audit" 2>/dev/null || fail "no audit record for the cache"
    grep -q '"status":"success"' "$audit" 2>/dev/null || fail "the cache removal has no success record"
    ok "only the authorized cache was removed and it is in the audit log"
    printf 'NOTE: run verify-trash after the installer move, then verify-restore after History restore.\n'
}

verify_trash() {
    require_fixture
    [ ! -e "$installer" ] || fail "the installer is still in Downloads"
    [ -f "$trashed_installer" ] || fail "the installer is not in Trash"
    local expected actual
    expected=$(awk -v p="$installer" '$0 ~ p {print $1; exit}' "$manifest")
    actual=$(sha "$trashed_installer")
    [ -n "$expected" ] && [ "$expected" = "$actual" ] || fail "the Trashed installer content changed"
    grep -q '"eventType":"trash-intent"' "$audit" 2>/dev/null || fail "no durable Trash intent record"
    grep -q '"trashPath":"'"$trashed_installer"'"' "$audit" 2>/dev/null || fail "no Trash identity record"
    check_hashes
    ok "installer moved to Trash with matching content and audit identity"
}

verify_restore() {
    require_fixture
    [ -f "$installer" ] || fail "the installer was not restored to Downloads"
    [ ! -e "$trashed_installer" ] || fail "the restored installer is still in the Trash"
    local expected actual
    expected=$(awk -v p="$installer" '$0 ~ p {print $1; exit}' "$manifest")
    actual=$(sha "$installer")
    [ -n "$expected" ] && [ "$expected" = "$actual" ] || fail "the restored installer content changed"
    check_hashes
    ok "installer restored with original content; sentinel unchanged"
}

verify_all() {
    verify_execute
    verify_trash
    verify_restore
}

reset() {
    app_running && fail "MacMaid is still running; quit it before resetting the fixture"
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
    verify-trash) verify_trash ;;
    verify-restore) verify_restore ;;
    verify-all) verify_all ;;
    reset) reset ;;
    *)
        echo "usage: $0 {setup|launch|verify-cancel|verify-execute|verify-trash|verify-restore|verify-all|reset}" >&2
        exit 2
        ;;
esac
