#!/bin/bash
#
# Measure the released desktop binary as a process: startup to first window, idle CPU/RSS,
# threads and file descriptors, an active Duplicate Finder scan, post-scan retention and shutdown
# while that scan is still running.
#
#   scripts/bench/app-bench.sh <binary> <fixture-home> [runs]
#
# <fixture-home> is the `home` directory printed by scripts/bench/fixtures.sh. The app is launched
# with HOME and TMPDIR pointed at that fixture, so its scans never walk the real home. The
# Application inventory and Doctor still read system-wide /Applications metadata read-only, which
# is why the script refuses to run while another MacMaid instance is open.
#
# This is a measurement tool, not a test: it prints CSV rows and fails only when the app does not
# start, does not quit, or the fixture is wrong.
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "usage: $0 <binary> <fixture-home> [runs]" >&2
    exit 2
fi

binary=$1
fixture_home=$2
runs=${3:-5}

[ -x "$binary" ] || { echo "error: binary is not executable: $binary" >&2; exit 2; }
[ -d "$fixture_home" ] || { echo "error: fixture home does not exist: $fixture_home" >&2; exit 2; }
[ -d "$fixture_home/Library/Caches" ] || { echo "error: fixture does not look like a home" >&2; exit 2; }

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

sample_pid() {
    ps -o rss= -p "$1" 2>/dev/null | tr -d ' ' || true
}

thread_count() {
    ps -M -p "$1" 2>/dev/null | tail -n +2 | wc -l | tr -d ' '
}

fd_count() {
    lsof -p "$1" 2>/dev/null | tail -n +2 | wc -l | tr -d ' '
}

cpu_seconds() {
    # macOS prints MM:SS.ss for short CPU times and HH:MM:SS.ss once the hour is reached.
    ps -o cputime= -p "$1" 2>/dev/null | awk -F: 'NF == 2 {print ($1 * 60) + $2; found=1} NF == 3 {print ($1 * 3600) + ($2 * 60) + $3; found=1} END {if (!found) print 0}'
}

ui_ready() {
    /usr/bin/osascript >/dev/null 2>&1 <<APPLESCRIPT
tell application "System Events"
    tell (first application process whose unix id is $1)
        set frontmost to true
    end tell
end tell
APPLESCRIPT
}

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

quit_app() {
    /usr/bin/osascript >/dev/null 2>&1 <<APPLESCRIPT || true
tell application "System Events"
    tell (first application process whose unix id is $1)
        set frontmost to true
    end tell
    keystroke "q" using command down
end tell
APPLESCRIPT
}

wait_gone() {
    local pid=$1
    local waited=0
    while kill -0 "$pid" 2>/dev/null; do
        state=$(ps -o stat= -p "$pid" 2>/dev/null | tr -d ' ')
        case "$state" in
            Z*) break ;;
        esac
        if [ "$waited" -ge 300 ]; then
            return 1
        fi
        sleep 0.1
        waited=$((waited + 1))
    done
    wait "$pid" 2>/dev/null || true
    return 0
}

echo "run,startup_ms,idle_cpu_pct,idle_rss_kb,idle_threads,idle_fds,scan_ms,scan_peak_rss_kb,scan_peak_threads,scan_peak_fds,post_rss_kb,post_threads,post_fds,quit_while_scanning_ms,graceful_quit"

for run in $(seq 1 "$runs"); do
    HOME="$fixture_home" TMPDIR="$fixture_tmp" "$binary" >"$fixture_home/../app-run-$run.log" 2>&1 &
    pid=$!
    # The probe has its own 15 second limit; macOS does not ship a timeout command.
    startup=$("$probe" "$pid" 15000)
    ui_ready "$pid"
    sleep 4

    # Idle CPU is the cumulative CPU-time delta over a 4 second window, not the lifetime average.
    cpu_before=$(cpu_seconds "$pid")
    sleep 4
    cpu_after=$(cpu_seconds "$pid")
    idle_cpu=$(awk -v a="$cpu_before" -v b="$cpu_after" 'BEGIN {printf "%.2f", ((b - a) / 4.0) * 100.0}')
    idle_rss=$(sample_pid "$pid")
    idle_threads=$(thread_count "$pid")
    idle_fds=$(fd_count "$pid")

    # Duplicate Finder is the heaviest bounded scan in the fixture; tab 7 then Command-R.
    press "7" "$pid"
    sleep 0.4
    scan_started=$(python3 -c 'import time; print(time.time())' 2>/dev/null || date +%s)
    press "r" "$pid"

    peak_rss=0
    peak_threads=0
    peak_fds=0
    samples=0
    previous_cpu=$(cpu_seconds "$pid")
    was_active=0
    idle_streak=0
    # The scan is finished when its worker thread stops accumulating CPU time for six samples
    # (1.2 s). RSS and thread counts are sampled while it runs; FDs are heavier, so every fourth.
    while :; do
        sleep 0.2
        rss=$(sample_pid "$pid")
        threads=$(thread_count "$pid")
        if [ $((samples % 4)) -eq 0 ]; then
            fds=$(fd_count "$pid")
        else
            fds=$peak_fds
        fi
        [ -n "$rss" ] && [ "$rss" -gt "$peak_rss" ] && peak_rss=$rss
        [ -n "$threads" ] && [ "$threads" -gt "$peak_threads" ] && peak_threads=$threads
        [ -n "$fds" ] && [ "$fds" -gt "$peak_fds" ] && peak_fds=$fds
        now=$(cpu_seconds "$pid")
        if awk -v a="$previous_cpu" -v b="$now" 'BEGIN {exit !(b > a + 0.001)}'; then
            was_active=1
            idle_streak=0
        else
            idle_streak=$((idle_streak + 1))
        fi
        previous_cpu=$now
        samples=$((samples + 1))
        if [ "$was_active" = "1" ] && [ "$idle_streak" -ge 6 ]; then
            break
        fi
        if [ "$samples" -ge 150 ]; then
            break
        fi
    done
    scan_finished=$(python3 -c 'import time; print(time.time())' 2>/dev/null || date +%s)
    scan_ms=$(awk -v a="$scan_started" -v b="$scan_finished" 'BEGIN {printf "%.0f", (b - a) * 1000}')

    sleep 2
    post_rss=$(sample_pid "$pid")
    post_threads=$(thread_count "$pid")
    post_fds=$(fd_count "$pid")

    # Shutdown while a scan is active: start the same scan again, then quit through NSApplication.
    press "r" "$pid"
    sleep 0.4
    active_rss=$(sample_pid "$pid")
    quit_started=$(python3 -c 'import time; print(time.time())' 2>/dev/null || date +%s)
    quit_app "$pid"
    graceful=1
    for _ in 1 2 3; do
        sleep 1
        kill -0 "$pid" 2>/dev/null || break
        quit_app "$pid"
    done
    if kill -0 "$pid" 2>/dev/null; then
        # Accessibility can drop a synthetic keystroke; a SIGTERM is a real shutdown too, but the
        # row must say so instead of pretending the graceful path was measured.
        graceful=0
        kill -TERM "$pid" 2>/dev/null || true
    fi
    if ! wait_gone "$pid"; then
        echo "error: app did not exit while a scan was active (run $run)" >&2
        kill -KILL "$pid" 2>/dev/null || true
        exit 1
    fi
    quit_finished=$(python3 -c 'import time; print(time.time())' 2>/dev/null || date +%s)
    quit_ms=$(awk -v a="$quit_started" -v b="$quit_finished" 'BEGIN {printf "%.0f", (b - a) * 1000}')

    echo "$run,$startup,$idle_cpu,$idle_rss,$idle_threads,$idle_fds,$scan_ms,$peak_rss,$peak_threads,$peak_fds,$post_rss,$post_threads,$post_fds,$quit_ms,$graceful"
done

echo "# fixture: $fixture_home"
echo "# binary: $binary"
echo "# active scan: Duplicate Finder on the fixture"
echo "# active_rss_before_quit is sampled but not emitted; quit_while_scanning_ms covers shutdown"
