# MacMaid developer guide

MacMaid is a Rust-only macOS desktop application. The normative contribution rules live in
[`AGENTS.md`](AGENTS.md) and [`CONTRIBUTING.md`](CONTRIBUTING.md). Security boundaries are
documented in [`SECURITY.md`](SECURITY.md).

## Workspace

```text
crates/
  macmaid-core/   domain services, safety, review authorization, execution, audit
  macmaid-gui/    egui desktop app, views, worker threads, localization rendering
```

The GUI is the only product surface. There is no Python source, localhost server, CLI or TUI.

## Commands

```sh
make run           # launch the desktop app
make test          # cargo test --workspace
make check         # fmt + clippy + tests
make build-app     # build build/macos-app/MacMaid.app
make dmg           # create release DMG
make prod-install  # install to ~/Applications
```

## Core module map

| Module | Responsibility |
|---|---|
| `models.rs` | Cleanup items, risk levels, profiles, scan and operation results |
| `safety.rs` | Path normalization, protected roots, allowlists, ownership and symlink checks |
| `config.rs` | Preferences, whitelist, safe atomic writes, built-in MacMaid path protection |
| `review.rs` | Review plans, fingerprints, signed single-use tokens and generations |
| `operations.rs` | Staged typed destructive actions and the only GUI-ready execution API |
| `cleaner.rs` | Execution-time revalidation, deletion/Trash/command execution, audit |
| `fs_ops.rs` | Descriptor-anchored traversal, recursive deletion, exclusive Trash/restore |
| `scanner.rs` | Read-only cleanup candidate discovery |
| `analyzer.rs` | Recursive disk usage tree with cancellation and hardlink deduplication |
| `apps.rs` | Application discovery, exact component discovery, uninstall revalidation |
| `developer.rs` | Developer cache inventory and recognized-section revalidation |
| `purge.rs` | Project artifact discovery with project-marker validation |
| `duplicates.rs` | Size → prefix hash → full SHA-256 duplicate groups |
| `large_files.rs` | Large/old user file discovery |
| `smart_downloads.rs` | Downloads classification |
| `browser_storage.rs` | Disposable cache vs persistent browser data |
| `memory.rs` | Process RSS/CPU/growth and reviewed SIGTERM/SIGKILL |
| `snapshots.rs` | APFS local snapshot listing and reviewed thinning |
| `recovery.rs` | Restore items still present in Trash |
| `reporting.rs` | Audit JSONL, free-space probes, operation history |
| `doctor.rs` | macOS capability diagnostics |
| `update.rs` | Channel-aware update checks |
| `i18n.rs` | Shared English/Turkish UI catalog |

## GUI module map

| Module | Responsibility |
|---|---|
| `app.rs` | App state, worker channel, action dispatch, review confirmation |
| `views/*` | Presentation and typed view actions |
| `modals/review_modal.rs` | Blocking, non-default destructive confirmation |
| `treemap_layout.rs` | Squarified rectangle layout and aggregate node handling |
| `treemap_cache.rs` | RAM-only session cache of treemap listings, bounded by entries and retained nodes, refreshed by epoch |
| `icons.rs` | Central monochrome icon catalog |
| `theme.rs` | Light/dark palette and egui style |

## Destructive flow

```text
View
  → returns a typed action
  → App calls OperationService::stage_*
  → Review modal shows plan
  → User clicks authorize (and opt-in when required)
  → OperationService::execute consumes token
  → core revalidates every target
  → cleaner/application/recovery service executes
  → audit record
  → view refreshes
```

Never add a destructive call directly to a view or to `app.rs`.

## Threading

Scans and mutations run on worker threads. Results return through the single typed
`WorkerMessage` channel. Do not block the UI thread with filesystem traversal or subprocesses.

## Preferences

`Config::load_settings()` reads language and theme. `AppSettings` is persisted after a UI change.
The configuration directory must remain user-owned and free of symlink ancestors.

## Localization

All user-visible strings are English keys passed to `translate(key, Language)`. Add both English
and Turkish catalog entries before using a new key.
