# MacMaid architecture

MacMaid is a two-crate Rust workspace. The desktop application is the only product surface; there is no Python runtime, localhost web server, CLI or TUI.

```text
┌───────────────────────────────────────────────────────────────┐
│                 macmaid-gui (egui / eframe)                  │
│ sidebar · views · review modal · worker channels · settings  │
└───────────────────────────────┬───────────────────────────────┘
                                │ typed calls only
┌───────────────────────────────▼───────────────────────────────┐
│                      macmaid-core                            │
│                                                               │
│  operations ── review authorization ── cleaner                │
│      │                 │                    │                │
│      ├── scanner       ├── safety           ├── fs_ops       │
│      ├── apps          ├── config           ├── recovery     │
│      ├── analyzer      └── models           └── reporting    │
│      ├── developer                                            │
│      ├── duplicates / large files / downloads                 │
│      ├── browser storage / snapshots / doctor / update        │
│      └── memory                                               │
└───────────────────────────────────────────────────────────────┘
```

## Dependency direction

`macmaid-gui` may import `macmaid-core`. `macmaid-core` never imports GUI code. View modules render state and return typed actions; they do not perform filesystem mutation.

## Mutation lifecycle

```text
Discover
  → Classify
  → Validate path / ownership / whitelist
  → Build exact ReviewPlan
  → Issue short-lived, plan-bound token
  → User reviews and confirms
  → Consume token once
  → Revalidate every target at execution time
  → Execute through descriptor-anchored operations
  → Verify source/destination post-conditions
  → Append item and summary audit records
```

`OperationService` is the only destructive-entry module used by the desktop application. A `StagedOperation` owns both the review token and the typed action, so the GUI cannot reconstruct or substitute a different action after review.

## Filesystem safety

- `safety.rs` owns lexical validation, protected roots, cleanup allowlists, ownership checks, Trash/user-file scopes and symlink-ancestor rejection.
- `fs_ops.rs` performs no-follow descriptor traversal, recursive deletion, atomic non-overwriting Trash moves and exclusive restore.
- `cleaner.rs` owns execution-time revalidation, root refusal, application-closed checks, post-condition verification, audit records and reclaim accounting.
- `config.rs` protects settings/whitelist state with ownership, symlink, atomic-write and fail-closed checks.
- `recovery.rs` restores only from `~/.Trash`, never overwrites an existing destination and uses `RENAME_EXCL`.

## UI threading

`macmaid-gui` runs filesystem scans and mutations on worker threads. One typed `WorkerMessage`
channel returns results to the UI. Long-running work keeps the render loop responsive, and
destructive actions are never executed on the UI thread.

The channel is bounded (`WORKER_QUEUE_CAPACITY`) and the render loop drains at most
`MAX_WORKER_MESSAGES_PER_FRAME` messages per frame, so a burst of worker output cannot turn one
frame into unbounded work. Every scan result carries the generation that started it and every
Storage Treemap result carries its epoch, so a superseded result is dropped instead of repainting
or clearing a newer one.

## GUI controller layout

`MacMaidGuiApp` is the coordinator, not the whole application. Its modules split by responsibility:

| Module | Responsibility |
| --- | --- |
| `app.rs` | window state, navigation, persistence hooks, frame entry point |
| `app/messages.rs` | bounded worker queue constants, `WorkerMessage`, `TreemapUpdate` |
| `app/workers.rs` | draining the queue and applying each result to its view state |
| `app/scans.rs` | starting scans and refreshing the view that owns them |
| `app/treemap.rs` | one walk at a time, epoch checks, cached-listing reuse |
| `app/actions.rs` | routing a view action into a scan, a staged review or a setting |
| `app/shortcuts.rs` | keyboard shortcuts, refused while a review modal is open |
| `app/tests.rs` | regression suite for the controller's public behavior |

Views under `crates/macmaid-gui/src/views/` render state and return typed actions; they never call a
mutating core function. The destructive path always runs through `OperationService`.

## Verification harnesses

- `scripts/test-sandboxed.sh` runs the workspace suite inside `sandbox-exec` with a disposable
  `HOME`/`TMPDIR`. It denies TCP/UDP, writes outside the fixture and signals to unrelated
  processes, and restricts Unix socket bind/connect to paths below the fixture, so host Docker and
  SSH agent sockets are unreachable. Positive and negative probes for each boundary run before any
  test; the harness fails closed when a probe fails. CI runs it in the quality gate and the release
  workflow.
- `scripts/bench/fixtures.sh` builds disposable 1k/10k/100k-file homes with hard links, sparse
  files, a deep chain, Unicode names, an unreadable directory and duplicate content.
- `crates/macmaid-core/examples/scan_bench.rs` times Smart Clean, Project Purge, Duplicate Finder,
  Large Files, Storage Treemap, Developer Storage, the application inventory and cancellation.
- `scripts/bench/app-bench.sh` measures native startup to first window, idle CPU/RSS, threads, file
  descriptors, active-scan memory and shutdown with a worker active. `scripts/bench/stress-app.sh`
  repeats navigation and rescans and reports the resource series over 100 cycles.
- `crates/macmaid-gui/examples/ui_visual_capture.rs` renders populated views with fixture data and
  writes the screenshots used in the README; it never scans the filesystem or stages an operation.
- `scripts/manual-smoke.sh` creates and verifies the disposable home used by the mandatory manual
  review/cancel/execute/restore checklist in `docs/MANUAL_SMOKE_TEST.md`.

## Data layout

- `~/.config/macmaid/whitelist`
- `~/.config/macmaid/settings.json`
- `~/Library/Logs/MacMaid/operations.jsonl`
- `~/.Trash`

The configuration and log directory are protected from every cleanup scan.
