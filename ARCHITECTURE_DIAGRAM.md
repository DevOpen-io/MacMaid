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

`macmaid-gui` runs filesystem scans and mutations on worker threads. One typed `WorkerMessage` channel returns results to the UI. Long-running work keeps the render loop responsive, and destructive actions are never executed on the UI thread.

## Data layout

- `~/.config/macmaid/whitelist`
- `~/.config/macmaid/settings.json`
- `~/Library/Logs/MacMaid/operations.jsonl`
- `~/.Trash`

The configuration and log directory are protected from every cleanup scan.
