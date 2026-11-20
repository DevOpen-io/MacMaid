# MacMaid Agent Rules

All contributors — human or agent — must follow the engineering standard in
[`CONTRIBUTING.md`](CONTRIBUTING.md). Read it before making changes.

MacMaid is a **Rust-only macOS desktop application**. The workspace contains:

- `crates/macmaid-core` — shared domain logic and safety boundaries
- `crates/macmaid-gui` — egui/eframe desktop presentation

There is no Python runtime, localhost Web UI, CLI or TUI product surface. Do not reintroduce them.

## Mandatory Quality Gate

No change is ready while any of these commands fails:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Rules:

- Clippy warnings are errors.
- Do not add `#[allow(...)]` to hide a real problem.
- Do not weaken a safety test to make a change pass.
- Do not narrow lint or test scope.
- Critical safety changes require a regression test that fails when the guarded invariant is intentionally removed.

In short:

**Clippy or tests failing → no merge.**

## Core and UI Separation

`macmaid-core` owns scanning, analysis, review planning, authorization, filesystem mutation,
process control, application removal, project purge, recovery, reporting and configuration.

`macmaid-gui` may import core modules. Core must never import GUI modules.

- Never duplicate scanning, deletion, uninstall, purge or safety logic inside a view.
- Extend the core API first, then call it from the desktop view.
- A destructive GUI action must be staged through `OperationService`; views must not call a mutating core function directly.
- The GUI must not reconstruct a destructive action from display strings after review.

## Safety Contract

Preserve these invariants:

- Never run the product as root.
- A scan is not authorization.
- Every destructive action requires an explicit review plan and a consumed single-use token.
- Revalidate paths, ownership, whitelist and application/process identity at execution time.
- Reject symlinked ancestors for destructive operations.
- Use descriptor-anchored filesystem operations.
- Trash moves must use exclusive rename and post-condition verification.
- Never replace a manager-owned uninstall with raw recursive deletion.
- Graceful process stop must never automatically escalate to SIGKILL.
- If safety cannot be proven, fail closed.

Do not simplify safety-critical code to reduce line count.

## Testing Standard

Tests must test public behavior, not only internal helpers.

Include negative tests for safety-sensitive changes, including where applicable:

- symlink traversal
- path traversal
- ownership mismatch
- stale or reused review token
- changed review plan
- missing user-data opt-in
- PID reuse / process identity change
- duplicate group losing every copy
- unrecognized developer cache
- protected application/config/log paths
- Trash collision / restore collision
- cancellation returning failure, not partial success

Mocks and fixtures must preserve real dependency behavior. A test that cannot fail is not coverage.

## UI and Localization

Every user-visible string in the desktop UI must have English and Turkish entries in
`crates/macmaid-core/src/i18n.rs` and must be rendered through `translate()`.

Do not introduce untranslated labels, empty states, hints, confirmations, errors, progress text or history text.

The UI must remain usable in light and dark appearance and must provide an explicit review barrier before destructive actions. Enter must never be the default destructive action.

## Icons

All interface icons come from `crates/macmaid-gui/src/icons.rs`.

- Do not mix emoji, Unicode pictographs or unrelated icon packs into the desktop UI.
- Add a missing icon once to the central `Icon` enum and painter.
- Use the same semantic icon for the same action across sidebar, cards, buttons and dialogs.

## Versioning

After a user-visible change, update the version before completing the task. MacMaid uses Semantic Versioning:

- **MAJOR**: incompatible public/UI behavior or required migration
- **MINOR**: backwards-compatible features or substantial new capabilities
- **PATCH**: compatible bug fixes, safety fixes, UI fixes and internal improvements

For `0.x`, use `0.(MINOR + 1).0` for incompatible changes and `0.MINOR.(PATCH + 1)` for compatible fixes.

Keep synchronized:

- `Cargo.toml` (`workspace.package.version`)
- `Cargo.lock`
- app bundle metadata generated at build time from `Cargo.toml`

Never create, move, amend or push Git tags. The release CI job creates the immutable
`v<version>` tag.

## Verification Before Reporting Completion

Run and report:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/build-macos-app.sh
```

Also run `./scripts/create-dmg.sh` when packaging behavior changed.

Do not claim a release is ready without a successful application-bundle build and a manual smoke test of scan → review → cancel, and scan → review → execute on a disposable target.
