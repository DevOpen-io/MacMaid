# Manual smoke test

This is the human step required by `AGENTS.md`. It takes about five minutes, touches only a
disposable fake HOME, and needs no Full Disk Access, no administrator password and no network.

Automated tests cannot click the Safety Review controls: the accessibility tree exposes the
window but not the egui widgets, and screen recording is a separate macOS permission. Do not
bypass those controls or the review barrier to make this test automatable.

## 1. Prepare the fixture

From the repository root:

```sh
./scripts/manual-smoke.sh setup
```

Expected: `PASS: fixture created`, and the printed launch command. The fixture is
`build/manual-smoke`, ignored by Git. It contains:

| Path | Purpose |
| --- | --- |
| `home/Library/Caches/com.example.smoketest/cache.bin` | the disposable cache to review |
| `home/Library/Caches/com.example.smoketest-protected/keep.bin` | whitelisted cache that must survive |
| `home/Downloads/macmaid-smoke-installer.dmg` | old installer for the Trash/restore path |
| `home/Documents/sentinel.txt` | must never change |
| `home/.config/macmaid/whitelist` | protects the `*-protected` cache |
| `home/Library/Logs/MacMaid/operations.jsonl` | created by the app; audit records |

The fixture is a fake home. Never run this test with the real `HOME` and never move real files.

## 2. Launch

```sh
./scripts/manual-smoke.sh launch
```

Expected: the app opens in Smart Clean with English and the dark theme (the fixture has no
settings). The storage summary shows the fake home's small size, not the real disk size.

## 3. Scan and cancel

1. Wait for the scan to finish (or press `Command-R`).
2. Select the row named `com.example.smoketest` (not `com.example.smoketest-protected`).
3. Choose **Review selected**.
4. Confirm the Safety Review lists the exact cache path and the recovery mode.
5. Choose **Cancel**.

Expected: the review closes, the item stays selected, and nothing was deleted.

Verify from a second terminal:

```sh
./scripts/manual-smoke.sh verify-cancel
```

Expected: `PASS: the cancelled review changed nothing`, `PASS: whitelisted cache untouched`,
`PASS: sentinel unchanged`.

## 4. Authorize and verify

1. Choose **Review selected** again (the same row is still selected).
2. Read the target, then choose **Authorize & Execute**.
3. Wait for the completion banner.

Verify:

```sh
./scripts/manual-smoke.sh verify-execute
```

Expected: `PASS: only the authorized cache was removed and it is in the audit log`,
`PASS: whitelisted cache untouched`, `PASS: sentinel unchanged`.

The whitelisted cache must still exist even though it is a sibling cache.

## 5. Trash and restore

1. Open **Smart Clean** again and scan.
2. Select the `macmaid-smoke-installer.dmg` installer row.
3. **Review selected** → **Authorize & Execute** (this move is recoverable through the Trash).
4. Verify the move before touching History:

```sh
./scripts/manual-smoke.sh verify-trash
```

Expected: `PASS: installer moved to Trash with matching content and audit identity`. It checks the
original is gone, the Trash copy has the original SHA-256 and the JSONL has both the durable
`trash-intent` and the destination identity.

5. Open **History & Recovery** and find the two operations.
6. Restore `macmaid-smoke-installer.dmg`.

Verify:

```sh
./scripts/manual-smoke.sh verify-restore
```

Expected: `PASS: installer restored with original content; sentinel unchanged`. It compares the
restored file with the setup hash and confirms the Trash copy is gone.

The cache removal is permanent and has no restore button; the installer move does. `verify-all`
runs the execute, trash and restore checks together after the full sequence.

## Isolation limits and the stronger account procedure

`HOME`/`TMPDIR` make the *review targets* disposable, but they are not a filesystem jail: the
binary could still write elsewhere. The verifier therefore checks hashes and unexpected entries in
the fixture, and `reset` refuses while any MacMaid process is running.

For stronger isolation, use a dedicated non-administrator macOS test account:

1. Create a standard (not admin) user in System Settings → Users & Groups.
2. Log in to that account and re-run `./scripts/manual-smoke.sh setup` and `launch` from a checkout
   owned by that account. Its real home is disposable too, so a mistake cannot reach the
   maintainer's files.
3. Repeat the checklist, then delete the account. Do not grant Full Disk Access, Accessibility or
   Screen Recording to the test account.

`sandbox-exec` is used for the automated headless suite. It is not used for this GUI checklist
because the window server, accessibility and GPU services need a profile that is not verified for
this application; claiming it would be a false isolation guarantee. The dedicated-account
procedure is the verified fallback. **The stronger account pass is NOT VERIFIED until a maintainer
performs it.**

## 6. Quit and clean up

Quit with `Command-Q`, then:

```sh
./scripts/manual-smoke.sh reset
```

Expected: `PASS: fixture removed`.

## Container runtime checklist (read-only)

Run this only on a machine that already has Docker Desktop, OrbStack, Colima or Lima installed.
The check must not start, stop or reconfigure a runtime.

1. Open the app with the normal home (not the smoke fixture).
2. Go to **Developer Storage** and find the container runtime card.
3. Confirm the card shows host disk usage and, for a running engine, the image/container/volume/
   build-cache breakdown.
4. Compare the breakdown with the runtime's own output, for example
   `docker --host unix://$HOME/.docker/run/docker.sock system df --format json`.
5. Confirm there is no Start, Stop, Prune or Clean button and no review target for runtime data.
6. Stop one runtime and rescan: the card must say it is not running and must not attempt to start
   it.

Mark PASS only when the numbers match and no runtime state changed.

## What is covered automatically

- Review arm delay, expiry, cancel, Enter refusal and extra opt-in: `review_modal_tests.rs`,
  `app/tests.rs`.
- Replaced target after review is refused: `review_hardening_tests.rs`.
- Trash collision/restore identity, protected paths and audit ordering: core integration tests.
- Cancellation, stale results and worker queues: controller tests and the sandboxed suite.

The manual test above is still required because it exercises the actual window, the actual
checkbox/button hit areas and the real macOS Trash in one session.
