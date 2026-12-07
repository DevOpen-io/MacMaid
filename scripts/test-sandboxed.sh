#!/bin/bash
#
# Run the whole MacMaid test suite with network and filesystem isolation.
#
#   ./scripts/test-sandboxed.sh            # compile offline, then run every test executable
#   ./scripts/test-sandboxed.sh --keep     # keep the disposable fixture for inspection
#   ./scripts/test-sandboxed.sh --skip-self-check   # skip the enforcement probes (not recommended)
#   ./scripts/test-sandboxed.sh -- --nocapture
#
# What the harness does:
#
#   1. Compiles every workspace test target with `cargo test --no-run --offline`. Nothing is
#      executed in this phase and nothing is downloaded; a missing crate in the cargo cache is a
#      hard failure instead of a network fetch.
#   2. Discovers the test executables from cargo's JSON artifact messages, so a stale binary in
#      `target/debug/deps` is never executed by accident.
#   3. Runs each executable under `sandbox-exec` with `HOME` and `TMPDIR` pointing at a fresh
#      disposable fixture below `build/test-sandbox/`. The sandbox denies TCP/UDP network access,
#      all writes outside that fixture (plus `/dev/null` and `/dev/tty`) and every signal to a
#      process outside the sandbox, so a process-control test can only signal the children it
#      started. Local Unix-socket binds stay allowed for IPC fixtures; they are not network
#      access.
#      Before anything runs, a self-check proves each of these boundaries is enforced.
#   4. Always runs `cargo test --workspace --doc` inside the same sandbox, with the doctest build
#      directory below the fixture. Doctests execute through rustdoc, so they need their own
#      sandboxed build; a doctest failure fails the harness like any other target.
#
# Limits: `sandbox-exec` is a defense-in-depth boundary, not a replacement for the product's own
# review, token and path-revalidation checks. Test executables are still normal user processes,
# and this harness does not prove anything about the production app bundle.
#
# The fixture lives under `build/` rather than `/private/tmp` on purpose: the product treats
# `/private/tmp` as a cleanup root, so a fixture there could weaken negative assertions about
# writes outside the isolated home.

set -euo pipefail

readonly SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
readonly REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd -P)"
readonly SANDBOX_EXEC="/usr/bin/sandbox-exec"
readonly FIXTURE_PARENT="$REPO_ROOT/build/test-sandbox"

usage() {
    awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}"
}

keep_fixture=0
self_check=1
test_args=()

while (($# > 0)); do
    case "$1" in
        --keep)
            keep_fixture=1
            shift
            ;;
        --self-check)
            # Kept for compatibility: the self-check now always runs.
            self_check=1
            shift
            ;;
        --skip-self-check)
            self_check=0
            shift
            ;;
        --help | -h)
            usage
            exit 0
            ;;
        --)
            shift
            test_args=("$@")
            break
            ;;
        *)
            test_args+=("$1")
            shift
            ;;
    esac
done

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "error: this harness needs macOS because it isolates execution with sandbox-exec" >&2
    exit 2
fi

if [[ ! -x "$SANDBOX_EXEC" ]]; then
    echo "error: $SANDBOX_EXEC is unavailable; refusing to run tests without isolation" >&2
    exit 2
fi

if [[ "$(id -u)" == "0" ]]; then
    echo "error: run the test suite as a normal user, never as root" >&2
    exit 2
fi

# Resolve the toolchain locations before HOME is redirected for the sandboxed run, so the test
# processes see the real (read-only) cargo and rustup homes instead of the disposable fixture.
resolved_cargo_home="${CARGO_HOME:-${HOME}/.cargo}"
resolved_rustup_home="${RUSTUP_HOME:-${HOME}/.rustup}"

mkdir -p "$FIXTURE_PARENT"
# The fixture name is deliberately short. Tests bind Unix sockets under the disposable TMPDIR and
# macOS limits a socket path to just under 104 bytes; a timestamped directory name leaves too
# little room once the checkout path is long.
fixture="$(mktemp -d "$FIXTURE_PARENT/sb.XXXXXX")"
# Canonicalize so the fixture path has no symlinked ancestors, which the product rejects.
fixture="$(cd "$fixture" && pwd -P)"
fixture_home="$fixture/home"
fixture_tmp="$fixture/tmp"
profile_path="$fixture/sandbox.sb"
artifact_log="$fixture/cargo-test-artifacts.json"
executable_list="$fixture/test-executables.txt"

cleanup() {
    local status=$?
    trap - EXIT INT TERM HUP
    if [[ -n "${fixture:-}" && -d "$fixture" ]]; then
        if ((keep_fixture == 1)); then
            echo "fixture kept at: $fixture"
        else
            case "$fixture" in
                "$FIXTURE_PARENT"/sb.*) rm -rf -- "$fixture" ;;
                *) echo "refusing to remove unexpected path: $fixture" >&2 ;;
            esac
        fi
    fi
    exit "$status"
}
trap cleanup EXIT INT TERM HUP

mkdir -p \
    "$fixture_home/Downloads" \
    "$fixture_home/Desktop" \
    "$fixture_home/Documents" \
    "$fixture_home/Pictures" \
    "$fixture_home/Library/Caches" \
    "$fixture_home/Library/Logs" \
    "$fixture_home/Library/Application Support" \
    "$fixture_home/.config" \
    "$fixture_home/.Trash" \
    "$fixture_tmp"
chmod 700 "$fixture_home/.Trash"

# A local Unix socket is IPC, not network access: the runtime-inventory test binds and connects to
# one to prove the Docker CLI is asked about the exact socket it discovered. TCP/UDP stays fully
# denied. Socket binds and connects are restricted to paths below the fixture, so an existing
# Docker socket, SSH agent or any other host IPC endpoint is unreachable even though it is a local
# Unix socket. The self-check below proves both halves of that boundary.
cat >"$profile_path" <<EOF
(version 1)
(allow default)
(deny network*)
(allow network-bind (local unix-socket (subpath "$fixture")))
(allow network-outbound (remote unix-socket (subpath "$fixture")))
(deny signal)
(allow signal (target same-sandbox))
(deny file-write*)
(allow file-write*
    (subpath "$fixture")
    (literal "/dev/null")
    (literal "/dev/tty"))
EOF

sandboxed() {
    env \
        HOME="$fixture_home" \
        TMPDIR="$fixture_tmp" \
        CARGO_HOME="$resolved_cargo_home" \
        RUSTUP_HOME="$resolved_rustup_home" \
        CARGO_NET_OFFLINE=true \
        "$SANDBOX_EXEC" -f "$profile_path" "$@"
}

run_network_probe() {
    local port="" candidate pid=""
    for candidate in 49157 52343 55373 58679; do
        if ! /usr/bin/nc -z -w 1 127.0.0.1 "$candidate" >/dev/null 2>&1; then
            port="$candidate"
            break
        fi
    done
    if [[ -z "$port" ]]; then
        echo "  warning: no free local port for the outbound network probe; probe skipped"
        return 1
    fi

    /usr/bin/nc -l 127.0.0.1 "$port" -k </dev/null >/dev/null 2>&1 &
    pid=$!
    sleep 1
    if ! /usr/bin/nc -z -w 2 127.0.0.1 "$port" >/dev/null 2>&1; then
        kill "$pid" 2>/dev/null || true
        echo "  warning: local listener never accepted a connection; probe skipped"
        return 1
    fi
    if sandboxed /usr/bin/nc -z -w 2 127.0.0.1 "$port" >/dev/null 2>&1; then
        kill "$pid" 2>/dev/null || true
        echo "  failed: the sandbox allowed an outbound connection" >&2
        return 2
    fi
    kill "$pid" 2>/dev/null || true
    echo "  ok: outbound connections are denied (listener reachable outside the sandbox)"
    return 0
}
run_self_check() {
    local status=0
    echo "==> sandbox self-check"
    if sandboxed /usr/bin/touch "$fixture_tmp/write-inside" >/dev/null 2>&1; then
        echo "  ok: writes inside the fixture are allowed"
    else
        echo "  failed: writes inside the fixture were rejected" >&2
        status=1
    fi
    if sandboxed /usr/bin/touch "$FIXTURE_PARENT/self-check-escape-$$" >/dev/null 2>&1; then
        echo "  failed: writes outside the fixture were allowed" >&2
        rm -f -- "$FIXTURE_PARENT/self-check-escape-$$"
        status=1
    else
        echo "  ok: writes outside the fixture are rejected"
    fi
    local outside_pid
    /bin/sleep 30 &
    outside_pid=$!
    if sandboxed /bin/kill -0 "$outside_pid" >/dev/null 2>&1; then
        echo "  failed: the sandbox may signal a process outside it" >&2
        status=1
    else
        echo "  ok: signals to processes outside the sandbox are denied"
    fi
    kill "$outside_pid" 2>/dev/null || true
    if sandboxed /bin/sh -c '/bin/sleep 20 & child=$!; kill "$child"' >/dev/null 2>&1; then
        echo "  ok: a sandboxed test can still stop the child it started"
    else
        echo "  failed: a sandboxed process could not stop its own child" >&2
        status=1
    fi
    # A fixture-local Unix socket must work: the container-runtime test binds and connects to one.
    if sandboxed /usr/bin/python3 -c '
import socket, sys
path = sys.argv[1]
server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
server.bind(path)
server.listen(1)
client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
client.connect(path)
client.close()
server.close()
' "$fixture_tmp/ipc-positive.sock" >/dev/null 2>&1; then
        echo "  ok: fixture-local Unix socket IPC is allowed"
    else
        echo "  failed: fixture-local Unix socket IPC was rejected" >&2
        status=1
    fi
    # A socket outside the fixture must be unreachable for both bind and connect. The listener is
    # created by the harness, outside the sandbox, so this proves the profile rather than a missing
    # server. It never touches a real Docker or SSH agent socket.
    outside_socket="$FIXTURE_PARENT/ipc-outside-$$.sock"
    rm -f "$outside_socket" "$FIXTURE_PARENT/ipc-outside-bind-$$.sock"
    /usr/bin/python3 -c '
import socket, sys, time
server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
server.bind(sys.argv[1])
server.listen(2)
time.sleep(20)
' "$outside_socket" >/dev/null 2>&1 &
    outside_listener=$!
    sleep 1
    if sandboxed /usr/bin/python3 -c '
import socket, sys
client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
client.connect(sys.argv[1])
' "$outside_socket" >/dev/null 2>&1; then
        echo "  failed: the sandbox connected to a Unix socket outside the fixture" >&2
        status=1
    else
        echo "  ok: a Unix socket outside the fixture is unreachable"
    fi
    if sandboxed /usr/bin/python3 -c '
import socket, sys
server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
server.bind(sys.argv[1])
' "$FIXTURE_PARENT/ipc-outside-bind-$$.sock" >/dev/null 2>&1; then
        echo "  failed: the sandbox bound a Unix socket outside the fixture" >&2
        status=1
    else
        echo "  ok: binding a Unix socket outside the fixture is denied"
    fi
    kill "$outside_listener" 2>/dev/null || true
    rm -f "$outside_socket" "$FIXTURE_PARENT/ipc-outside-bind-$$.sock"
    local probe_status=0
    run_network_probe || probe_status=$?
    if ((probe_status == 2)); then
        status=1
    fi
    if ((status != 0)); then
        echo "error: sandbox enforcement self-check failed" >&2
        exit 1
    fi
}

if ((self_check == 1)); then
    run_self_check
fi

echo "==> compiling every workspace test target offline (nothing is executed)"
if ! (cd "$REPO_ROOT" && cargo test --workspace --all-targets --no-run --offline \
    --message-format=json-render-diagnostics) >"$artifact_log"; then
    echo "error: offline compilation of the test suite failed" >&2
    exit 1
fi

# cargo emits one JSON object per line. A test executable is an artifact whose *profile* has
# "test":true and that carries an executable path. The target object may also contain
# "test":true without the profile being a test profile, which is why the match is anchored on the
# "profile" object (it has no nested objects, so the match cannot spill past its closing brace).
# Libraries, build scripts and the plain GUI binary are filtered out; if cargo ever changes this
# shape the list stays empty and the harness fails instead of silently running nothing.
sed -n 's/.*"reason":"compiler-artifact".*"profile":{[^}]*"test":true}[^}]*"executable":"\([^"]*\)".*/\1/p' \
    "$artifact_log" | sort -u >"$executable_list"

found="$(wc -l <"$executable_list" | tr -d ' ')"
if [[ "$found" == "0" ]]; then
    echo "error: cargo reported no test executables; inspect $artifact_log" >&2
    exit 1
fi

echo "==> running $found test executable(s) inside the sandbox"
failed_executables=()
while IFS= read -r executable; do
    [[ -n "$executable" ]] || continue
    if [[ ! -x "$executable" ]]; then
        echo "error: discovered test executable is missing or not executable: $executable" >&2
        exit 1
    fi
    echo "--- ${executable#"$REPO_ROOT"/}"
    if ((${#test_args[@]} > 0)); then
        if ! sandboxed "$executable" "${test_args[@]}"; then
            failed_executables+=("$executable")
        fi
    else
        if ! sandboxed "$executable"; then
            failed_executables+=("$executable")
        fi
    fi
done <"$executable_list"

echo "==> running workspace doctests inside the sandbox"
mkdir -p "$fixture/doctest-target"
if ! (cd "$REPO_ROOT" && env \
    HOME="$fixture_home" \
    TMPDIR="$fixture_tmp" \
    CARGO_HOME="$resolved_cargo_home" \
    RUSTUP_HOME="$resolved_rustup_home" \
    CARGO_NET_OFFLINE=true \
    CARGO_TARGET_DIR="$fixture/doctest-target" \
    "$SANDBOX_EXEC" -f "$profile_path" "$(command -v cargo)" test --workspace --doc --offline); then
    echo "error: sandboxed doctest run failed" >&2
    failed_executables+=("doctests")
fi

if ((${#failed_executables[@]} > 0)); then
    echo "FAILED: ${#failed_executables[@]} of $found test target(s)" >&2
    for executable in "${failed_executables[@]}"; do
        echo "  - ${executable#"$REPO_ROOT"/}" >&2
    done
    exit 1
fi

echo "PASSED: $found test executable(s) ran under the sandboxed network and write boundary"
