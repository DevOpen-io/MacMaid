#!/bin/bash
#
# Resource stress: repeated navigation and rescans in one long-lived process.
#
#   scripts/bench/stress-app.sh <binary> <fixture-home> [cycles]
#
# The app runs with HOME/TMPDIR pointed at the fixture, so every scan is read-only over disposable
# files. Each cycle opens a different module and asks it to rescan; every tenth cycle samples
# resident memory, threads and file descriptors. The script prints a CSV so allocator retention
# and a real leak can be told apart by looking at the whole series, not one delta.
#
# Review confirm/cancel cycles and Treemap epoch/cancellation cycles are exercised by the
# controller's unit tests; a keyboard-driven process cannot click those controls without
# weakening the review barrier.
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "usage: $0 <binary> <fixture-home> [cycles]" >&2
    exit 2
fi

binary=$1
fixture_home=$2
cycles=${3:-100}

[ -x "$binary" ] || { echo "error: binary is not executable: $binary" >&2; exit 2; }
[ -d "$fixture_home/Library/Caches" ] || { echo "error: not a fixture home: $fixture_home" >&2; exit 2; }

if pgrep -f 'MacMaid.app/Contents/MacOS/MacMaid' >/dev/null 2>&1; then
    echo "error: another MacMaid bundle process is running; quit it first" >&2
    exit 2
fi

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
probe="$repo_root/build/bench/window-ready"
if [ ! -x "$probe" ]; then
    swiftc -O "$repo_root/scripts/bench/window-ready.swift" -o "$probe"
fi
fixture_tmp="$fixture_home/../tmp"
mkdir -p "$fixture_tmp"

press() {
    local keys=$1
    /usr/bin/osascript >/dev/null 2>&1 <<APPLESCRIPT
tell application "System Events"
    tell (first application process whose unix id is $2)
        set frontmost to true
    end tell
    keystroke "$keys" using command down
end tell
APPLESCRIPT
}

wait_gone() {
    local pid=$1 waited=0
    while kill -0 "$pid" 2>/dev/null; do
        # A child that exited but has not been reaped is a zombie; kill -0 still succeeds for it.
        state=$(ps -o stat= -p "$pid" 2>/dev/null | tr -d ' ')
        case "$state" in
            Z*) break ;;
        esac
        [ "$waited" -ge 300 ] && return 1
        sleep 0.1
        waited=$((waited + 1))
    done
    wait "$pid" 2>/dev/null || true
}

rss() { ps -o rss= -p "$1" 2>/dev/null | tr -d ' ' || true; }
threads() { ps -M -p "$1" 2>/dev/null | tail -n +2 | wc -l | tr -d ' '; }
fds() { lsof -p "$1" 2>/dev/null | tail -n +2 | wc -l | tr -d ' '; }

HOME="$fixture_home" TMPDIR="$fixture_tmp" "$binary" >"$fixture_home/../stress-app.log" 2>&1 &
pid=$!
trap 'kill -TERM "$pid" 2>/dev/null || true' EXIT
startup=$("$probe" "$pid" 15000)
/usr/bin/osascript >/dev/null 2>&1 <<APPLESCRIPT
tell application "System Events"
    tell (first application process whose unix id is $pid) to set frontmost to true
end tell
APPLESCRIPT
sleep 2

echo "cycle,rss_kb,threads,fds"
baseline_rss=$(rss "$pid")
for cycle in $(seq 1 "$cycles"); do
    # Modules 1, 3, 4, 6, 7, 8, 9 have bounded rescans; 2 is deferred because the inventory
    # shells out to Homebrew and would dominate the loop.
    case $((cycle % 6)) in
        0) tab=1 ;;
        1) tab=3 ;;
        2) tab=4 ;;
        3) tab=6 ;;
        4) tab=7 ;;
        5) tab=8 ;;
    esac
    press "$tab" "$pid"
    sleep 0.1
    press "r" "$pid"
    sleep 0.15
    if [ $((cycle % 10)) -eq 0 ]; then
        sleep 0.8
        echo "$cycle,$(rss "$pid"),$(threads "$pid"),$(fds "$pid")"
    fi
done

# Inventory refresh, twice, to keep its icon/cache path in the same long-lived process.
for _ in 1 2; do
    press "2" "$pid"
    press "r" "$pid"
    sleep 3
done

sleep 3
final_rss=$(rss "$pid")
final_threads=$(threads "$pid")
final_fds=$(fds "$pid")
echo "# startup_ms=$startup baseline_rss_kb=$baseline_rss final_rss_kb=$final_rss final_threads=$final_threads final_fds=$final_fds"

# Shutdown while a duplicate scan is running.
press "7" "$pid"
press "r" "$pid"
sleep 0.4
quit_started=$(python3 -c 'import time; print(time.time())')
/usr/bin/osascript >/dev/null 2>&1 <<APPLESCRIPT || true
tell application "System Events"
    tell (first application process whose unix id is $pid) to set frontmost to true
    keystroke "q" using command down
end tell
APPLESCRIPT
sleep 0.5
if kill -0 "$pid" 2>/dev/null; then
    /usr/bin/osascript >/dev/null 2>&1 <<APPLESCRIPT || true
tell application "System Events"
    tell (first application process whose unix id is $pid) to set frontmost to true
    keystroke "q" using command down
end tell
APPLESCRIPT
fi
if ! wait_gone "$pid"; then
    echo "error: app did not quit with a worker active" >&2
    kill -TERM "$pid" 2>/dev/null || true
    exit 1
fi
quit_finished=$(python3 -c 'import time; print(time.time())')
awk -v a="$quit_started" -v b="$quit_finished" 'BEGIN {printf "# quit_during_scan_ms=%.0f\n", (b - a) * 1000}'
echo "# cycles=$cycles fixture=$fixture_home"
