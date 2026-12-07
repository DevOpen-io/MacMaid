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
  `HOME`/`TMPDIR`, no network and no signals outside the sandbox. It fails closed when the sandbox
  is unavailable, and CI runs it in both the quality gate and the release workflow.
- `crates/macmaid-core/examples/treemap_bench.rs` times the immediate listing, the measurement walk
  and the analyzer over a disposable fixture so a performance claim has a repeatable number.
- `crates/macmaid-gui/examples/ui_visual_capture.rs` renders populated views with fixture data and
  writes the screenshots used in the README; it never scans the filesystem or stages an operation.

## Data layout

- `~/.config/macmaid/whitelist`
- `~/.config/macmaid/settings.json`
- `~/Library/Logs/MacMaid/operations.jsonl`
- `~/.Trash`

The configuration and log directory are protected from every cleanup scan.
