<p align="center">
  <img src="assets/MacMaid-Logo.png" alt="MacMaid logo" width="120" height="120">
</p>

<h1 align="center">MacMaid</h1>

<p align="center">A safe, reviewed macOS cleaner built in Rust.</p>

MacMaid shows you the storage you can reclaim — caches, logs, old installers, duplicate files,
large downloads, unused applications and regenerable build artifacts — and never deletes anything
on its own. Every change is reviewed and explicitly authorized first. The native interface ships in
English and Turkish, in light and dark appearance.

## What it does

- **Smart Clean** — reclaimable caches, logs, diagnostics, installers and developer data in one
  reviewed pass.
- **App Uninstaller** — removes an app together with its leftovers. Homebrew-managed apps are
  removed through Homebrew; other apps and their selected components move to the Trash.
- **Project Purge** — finds build and dependency folders such as `target/`, `node_modules/`,
  `.venv/`, `build/` and `dist/` that can be regenerated.
- **Developer Storage** — Xcode, Cargo, Node.js, Python, Gradle, Bun and other tool caches, plus a read-only view of container runtimes (Docker Desktop, OrbStack, Colima profiles, Lima instances): host disk used by each VM and, when the runtime is running, the `docker system df` breakdown from its own socket. Runtime data is never cleaned or started by MacMaid.
- **Storage Treemap** — an interactive map of what occupies a folder.
- **Duplicate Finder** — byte-exact duplicate detection; at least one copy of every group is
  always kept.
- **Large & Old Files** — large user files, moved to the Trash only after explicit opt-in.
- **Smart Downloads** — installers, archives, stale partial downloads and verified copies.
- **Browser Privacy** — disposable browser caches; cookies, sessions and history are never
  selectable.
- **Memory & CPU** — process memory and CPU with a ten-minute growth window, a per-process
  history graph, the remaining measurement time and the parent application icon; graceful stop
  only by default.
- **Health & Doctor** — macOS capabilities, Full Disk Access limits and local snapshots.
- **History & Recovery** — operation history and restore of items still in the Trash.
- **Settings** — English/Turkish, light/dark, protected-path whitelist and update checks.

## Screenshots

Every screenshot is rendered by `crates/macmaid-gui/examples/ui_visual_capture.rs` with synthetic
fixture data: no user folder is scanned and nothing is staged or executed.

| Smart Clean (dark) | Storage Treemap |
| --- | --- |
| ![Smart Clean](docs/screenshots/smart-clean-dark-en.jpg) | ![Storage Treemap](docs/screenshots/treemap-dark-en.jpg) |

| Safety review | App Uninstaller |
| --- | --- |
| ![Safety review](docs/screenshots/review-dark-en.jpg) | ![App Uninstaller](docs/screenshots/apps-dark-en.jpg) |

| Developer Storage | Duplicate Finder |
| --- | --- |
| ![Developer Storage](docs/screenshots/developer-dark-en.jpg) | ![Duplicate Finder](docs/screenshots/duplicates-dark-en.jpg) |

The same views in the light appearance and in Turkish:

| Smart Clean (light) | Smart Clean (Türkçe) |
| --- | --- |
| ![Smart Clean light](docs/screenshots/smart-clean-light-en.jpg) | ![Smart Clean Turkish](docs/screenshots/smart-clean-dark-tr.jpg) |

## Safety

- Runs as a normal user; never uses `sudo`.
- A scan is not authorization: every change needs a reviewed plan and a single-use token.
- Paths are revalidated immediately before execution; protected paths and symlinked ancestors are
  refused.
- Trash moves never overwrite an existing item, and a restore only accepts the exact item MacMaid
  moved.
- Incomplete or failed scans cannot be used for cleanup. If safety cannot be proven, nothing
  happens.

## Requirements

- macOS 13 Ventura or newer
- Apple Silicon or Intel: the packaged DMG / Homebrew build is universal (arm64 + x86_64)
- Rust 1.88+ to build from source
- Full Disk Access is optional

## Install

### Homebrew

```sh
brew trust devopen-io/tap
brew tap DevOpen-io/tap
brew install --cask macmaid
```

### From source

```sh
git clone https://github.com/DevOpen-io/MacMaid.git
cd MacMaid
make prod-install
open ~/Applications/MacMaid.app
```

The app is ad-hoc signed, not notarized. If macOS blocks the first launch, open
**System Settings → Privacy & Security** and choose **Open Anyway**.

### Upgrading from 0.15.x

0.23.0 replaces the old Python CLI/TUI/Web application. The config directory
(`~/.config/macmaid`), whitelist and operation log are preserved, and the interface language is
imported on first launch.

## Build and test

```sh
make check                  # fmt, clippy and tests
make build-app              # build MacMaid.app
make dmg                    # build the DMG
BUILD_ARCH=universal make dmg  # build the universal (arm64 + x86_64) release DMG
./scripts/test-sandboxed.sh # full suite with network, IPC and write isolation
./scripts/bench/fixtures.sh build/bench/home-1k 1000   # disposable benchmark home
./scripts/manual-smoke.sh setup                        # fixture for the human review test
```

The mandatory human review/cancel/execute/restore checklist is in
[`docs/MANUAL_SMOKE_TEST.md`](docs/MANUAL_SMOKE_TEST.md).

## Data

- Preferences and whitelist: `~/.config/macmaid/`
- Operation history: `~/Library/Logs/MacMaid/operations.jsonl`
- Removed files: `~/.Trash`

`./uninstall.sh` removes the application; add `--purge-data` to also remove preferences,
whitelist and history.

## Links

- Bugs and features: [GitHub Issues](https://github.com/DevOpen-io/MacMaid/issues)
- Security: [private advisory](https://github.com/DevOpen-io/MacMaid/security/advisories/new)

## License

MIT
