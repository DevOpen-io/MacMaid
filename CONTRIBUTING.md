# Contributing to MacMaid

MacMaid is a macOS cleanup and maintenance application. It removes user files, terminates
processes and invokes Apple/package-manager tooling. Safety and correctness take priority over
code size, abstraction, or convenience.

Read [`AGENTS.md`](AGENTS.md) for the mandatory quality gate.

## Engineering priorities

1. Safety
2. Correctness
3. Backward-compatible behavior
4. Testability
5. Readability and maintainability
6. Performance
7. Code size

A refactor is successful only when behavior is preserved and guarantees are not weakened.

## Architecture

The product is a two-crate Rust workspace:

```text
crates/macmaid-core   domain logic, safety, authorization, mutation
crates/macmaid-gui    egui desktop views and threading adapters
```

Dependency direction is one-way: GUI → core.

- No Python, Web UI, HTTP server, CLI or TUI.
- No business logic in views.
- No direct destructive calls from a view.
- All destructive work goes through `macmaid_core::operations::OperationService`.
- `StagedOperation` binds the reviewed plan, token and typed action together.

## Safety contract

Preserve:

- normal-user execution only
- fail-closed behavior
- exact review plans and single-use tokens
- execution-time revalidation
- whitelist ownership/symlink checks
- descriptor-anchored deletion
- exclusive, non-overwriting Trash moves
- restore collision refusal
- PID plus start-time identity
- manager-first application/runtime removal
- no auto-escalation from SIGTERM to SIGKILL
- audit logging

Do not add a broad recursive fallback after a manager command fails.

## Change discipline

- Work in small stages.
- Run focused tests after each stage.
- Do not combine a safety refactor with unrelated UI work.
- Do not weaken or delete a failing test until you establish whether the production code or the documented contract is wrong.
- Do not use `#[allow(...)]` to silence Clippy.
- Do not add unsafe code without a narrow safety proof and negative tests.
- New user-visible text must be added to the English/Turkish catalog and rendered through `translate()`.
- New icons belong in `crates/macmaid-gui/src/icons.rs`.

## Testing standard

A test must be capable of rejecting incorrect code.

Critical safety changes require this cycle:

1. Correct implementation → pass.
2. Reintroduce the target bug temporarily → failing test.
3. Restore implementation → pass.

Useful mutations include:

- remove an ownership check
- allow a symlinked ancestor
- reuse a review token
- skip plan fingerprint validation
- allow every duplicate copy to be removed
- let SIGTERM escalate to SIGKILL
- accept a stale application bundle identity
- remove the per-group surviving-copy check
- turn a cancelled scan into a successful report
- replace exclusive rename with overwrite-capable rename

Temporary mutations must never remain in committed code.

Use focused integration tests with temporary directories. Do not execute destructive operations
against real user data.

## Required verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/build-macos-app.sh
./scripts/test-sandboxed.sh
```

The sandboxed suite runs the same tests with network and write isolation and fails closed if
`sandbox-exec` is unavailable. CI runs it in the quality gate and the release workflow, so a test
that needs an escape from its disposable `HOME`/`TMPDIR` fails before merge.

For packaging changes:

```sh
./scripts/create-dmg.sh build/macos-app/MacMaid.app build/macos-app/MacMaid.dmg
```

Manual smoke test before release:

1. Launch the app as a normal user.
2. Run a read-only scan.
3. Open a review and cancel.
4. Execute one operation against a disposable test file/directory.
5. Confirm the audit record and Trash result.
6. Restore the disposable item from History.

## Documentation

If behavior changes, update at least one of:

- `README.md`
- `SECURITY.md`
- `ARCHITECTURE_DIAGRAM.md`
- `FALLBACK_POLICY.md`
- this file

Do not leave historical architecture documents that describe removed Python/Web/CLI/TUI surfaces.

## Versioning

Use Semantic Versioning. For `0.x`:

- incompatible behavior: increment MINOR and reset PATCH
- compatible fix/feature: increment PATCH for fixes, MINOR for features

Keep `Cargo.toml` and `Cargo.lock` synchronized. Never create or move release tags.

## Pull request summary

Include:

- problem
- why existing behavior is insufficient
- invariants preserved
- safety implications
- tests and mutation proof
- verification commands
- remaining risks
