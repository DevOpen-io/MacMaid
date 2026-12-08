# MacMaid roadmap

MacMaid is a Rust desktop application. The former Python/Web/CLI/TUI migration is complete and
removed from the product.

## Release bar

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `cargo test --workspace` passes
- [ ] `./scripts/build-macos-app.sh` produces a launchable `.app`
- [ ] Manual scan → review → cancel test passes
- [ ] Manual scan → review → execute test passes on disposable data
- [ ] Trash history and restore verified
- [ ] English and Turkish UI reviewed
- [ ] README, SECURITY and architecture docs match current code
- [ ] Version synchronized in `Cargo.toml` and `Cargo.lock`
- [ ] Release CI creates a new immutable tag only after all checks pass

## Next engineering work

- [ ] Automated UI interaction coverage for review confirm/cancel paths
- [ ] Menubar quick-status surface
- [ ] First-run Full Disk Access guidance
- [ ] Signed and notarized release build
- [ ] Intel hardware smoke test of the universal DMG on Ventura
- [ ] Container card smoke test against Docker Desktop, OrbStack, Colima and Lima
- [ ] More localized languages

Completed:

- [x] Application icon extraction for the installed-app list
- [x] Universal (arm64 + x86_64) application bundle and DMG
- [x] Read-only container runtime inventory in Developer Storage
- [x] Sandboxed workspace test suite (`scripts/test-sandboxed.sh`) in CI
- [x] Minimum Rust 1.88 check and universal-bundle build in CI

## Out of scope

- localhost web application
- Python runtime
- terminal CLI/TUI product surfaces
- deleting browser sessions, cookies, credentials or user documents as “cache”
- running destructive work as root
