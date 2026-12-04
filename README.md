<p align="center">
  <img src="assets/MacMaid-Logo.png" alt="MacMaid logo" width="140" height="140">
</p>

<h1 align="center">MacMaid</h1>

<p align="center">
  A safe, reviewed macOS cleaner built as a native Rust desktop application.
</p>

MacMaid finds caches, logs, developer artifacts, duplicate files, old downloads, unused applications and recoverable storage without turning a scan into automatic deletion. It runs as a normal user, never requires `sudo`, and keeps every destructive action behind an explicit review step.

## Interface

MacMaid is a native desktop application with a macOS sidebar across all 13 views, colored module badges, a circular Smart Clean scan gauge, a live Mac Storage capacity indicator in the sidebar, and per-module safety assurance strips explaining exactly what is kept untouched. The original
MacMaid artwork is embedded as the app icon and sidebar branding, selection summaries keep the
selected item count and size visible across all subtabs before review, and the sidebar is keyboard navigable. Every destructive action passes through an explicit Safety Review modal with per-item risk pills, reversibility mode, live single-use token countdown, and an explicit non-Enter click barrier. English and Turkish text plus light and dark appearance are supported throughout.

The App Uninstaller shows each installed application with its own macOS bundle icon: the icon is
read locally through `NSWorkspace` in the scan worker, off the render frame, downscaled to one
cached texture per bundle path and reused by the list row and detail header. List icons span the
height of both text lines. The first texture upload happens on the GUI thread when the icon is
first drawn; later frames reuse it, and nothing is written to disk. A bundle whose icon read fails keeps the
shared catalogue glyph instead of disappearing, while a bundle macOS itself has no artwork for
shows macOS's generic application icon.

Every scanning view paints a compact live progress strip while its worker runs: the localized
stage, the path currently being read with the full path in its tooltip (when the column is too
narrow for the whole path the visible text keeps the file or folder name), a processed count only
where the scanner knows one, and an indeterminate bar instead of a percentage no scanner can know.
Stage changes — the next scan step, the start of a project artifact measurement, the first file of
a duplicate hashing pass — always reach the strip, while ordinary walk samples stay rate limited so
a scanner cannot flood the GUI thread. The Duplicate Finder counts walk entries only while it
walks, and drops the count when it shows the file it is hashing, because hashed files are not walk
entries. Progress belongs to the tab that started the scan, so a slow scan is never shown on another tab and
a superseded result cannot repaint or clear a newer one.

Every module has its own colour identity: a two-colour gradient that tints its sidebar badge, its
page header badge, its primary button and a soft glow in the window backdrop. Content sits on
translucent, borderless glass cards with a soft shadow over that backdrop; the review modal and
popups stay opaque so a destructive decision is always read on a solid surface. Effects are static
except where something is actually happening (the scan gauge, hover feedback), so the interface
stays calm. Content uses soft, borderless card surfaces and spacing instead of outlines. Lists truncate long
labels inside their column and scroll inside the window, so a populated App Uninstaller keeps the
application rows readable and the detail panel fully visible at the 960x640 minimum window size.

## Requirements

- macOS 13 Ventura or newer
- Apple Silicon for packaged DMG/Homebrew builds
- Rust 1.87+ only when building from source
- Full Disk Access is optional; without it, macOS-protected locations are reported instead of bypassed

## Install

### Homebrew

```sh
brew trust devopen-io/tap
brew tap DevOpen-io/tap
brew install --cask macmaid
```

### Local source install

```sh
git clone https://github.com/DevOpen-io/MacMaid.git
cd MacMaid
make prod-install
open ~/Applications/MacMaid.app
```

### Upgrading from 0.15.x

0.23.0 is the first release of the native Rust application; it replaces the Python CLI, TUI and
localhost Web UI. The desktop bundle is the only product surface.

The configuration directory is unchanged: MacMaid still uses `~/.config/macmaid`, and the
`whitelist` there is read as-is. On first launch the interface language is imported from the legacy
`preferences.json`; that file is left untouched, and new preferences are written to
`settings.json` next to it. The operation log path (`~/Library/Logs/MacMaid/operations.jsonl`) is
also unchanged: existing entries are preserved, and History lists the records written by this
version. Remove the old `macmaid` command from your shell if you created an alias for it.

Packaged builds are ad-hoc signed rather than notarized. If Gatekeeper blocks the first launch:

1. Open **System Settings → Privacy & Security**.
2. Choose **Open Anyway** for MacMaid.
3. Confirm **Open**.

You can also remove the quarantine attribute after verifying the release checksum:

```sh
xattr -dr com.apple.quarantine ~/Applications/MacMaid.app
```

## What it does

- **Smart Clean** — reviews disposable caches, logs, diagnostics, old installers and rebuildable developer data. The generic `~/Library/Caches` sweep skips caches that hold real state (JetBrains local history, Poetry virtual environments, Deno storage) and caches that have their own reviewed route (browsers, pip). Every item is checked again against its scanner's rule at execution, and the only manager command it runs is `brew cleanup` from a standard Homebrew prefix. Emptying the Trash is its own review: each Trash entry is listed by name, only those entries are deleted, and it can never share an operation with moves to the Trash. `/private/tmp` items younger than three days are not offered.
- **App Uninstaller** — lists installed applications with their bundle identifiers, sizes and the exact bundle-ID-derived components they leave behind. Ownership is proven before an action is offered: a Homebrew cask must declare the installed `.app` artifact, so removal runs `brew uninstall --cask <token>`; an App Store or unmanaged bundle moves to the Trash with its selected leftovers; a bundle owned by a pkg receipt, or one whose ownership cannot be verified, is refused with the owning package named. A running application is never removed. Every route is a reviewed plan with a single-use token, and execution re-verifies ownership, running state, bundle identity and every component path.
- **Project Purge** — searches the whole home folder for known build/dependency directories and
  reports one only when a valid project marker sits beside it and it occupies space. `target/` needs
  `Cargo.toml` or `pom.xml`; `build/` also needs the owning tool's own output inside it (Gradle,
  CMake, setuptools or Flutter); `dist/` must hold only built Python distributions or be ignored by
  the project's `.gitignore`. Hand-written `build/` and committed `dist/` folders are never offered. Library,
  Trash, hidden folders, version-control metadata, app/photo bundles and generated artifact
  directories are pruned, so artifact contents are never searched for nested projects. macOS
  controls folder access: it may ask for Desktop or Documents access, and a folder it refuses to
  open is omitted from the result instead of guessed at; root access is never used. Projects nested
  more than 32 directory levels below the home folder are not reported.
- **Developer Storage** — shows Xcode, Cargo, Node.js, Python, Gradle, Bun and related caches. Generated caches are revalidated against the owning tool before cleanup.
- **Memory & CPU** — displays process RSS, CPU and sustained growth. Graceful stop sends SIGTERM only; force stop is a separate, explicitly authorized SIGKILL.
- **Storage Treemap** — interactive squarified treemap that shows one folder level at a time, progressively. The immediate listing is published from metadata before any subfolder is opened: files already have their allocated bytes and folders start as pending, so the canvas is usable and navigation never waits for a walk. A background worker then measures each folder's recursive allocated bytes without building the descendant tree and publishes changed rows as they finish. Completed rows rank largest first; partial, pending and unavailable folders stay visibly distinct and remain reachable through a compact list below the canvas, which is also the route to zero-byte entries and the aggregated tail. One inode set covers each displayed folder: immediate files are accounted first, then subfolders in name order, so a shared hard link is counted once and a tile is that folder's share of the listing — opening a folder changes that accounting scope, and the number is allocated space, not a guarantee of reclaimable space. While measurement is incomplete the header is a subtotal; a folder whose descendants could not all be read is partial, and one that could not be opened is not measured instead of zero. Navigation cancels a stale walk and starts at most one replacement, and stale generation, epoch or path updates can neither repaint nor re-cache. Walking back through the breadcrumbs reuses the directories this session already finished measuring; only a finished listing is retained, Scan Current, Scan Home and Cmd+R always walk the disk again. When Trash or Project Purge removals complete cleanly with zero failures or skips, matching cached and visible listings are updated in place (removing deleted entries, subtracting exact child/ancestor byte deltas, adding moved bytes to `~/.Trash`, and evicting deleted subtrees or `~/.Trash` contents) so the treemap redraws without re-walking the directory tree from scratch; failed, partial, or unverified operations, restores, and in-flight walks fail closed by invalidating the cache. The listings are held in memory only and are never written to disk, and entries keep their exact native path for traversal and actions. Moving an item to Trash goes through the same review authorization, and execution revalidates the path and computes the recursive freed estimate instead of trusting the tile label; special folders and MacMaid's own data are protected.
- **Duplicate Finder** — size, 4 KiB prefix and full SHA-256 byte-exact matching with at least one copy preserved in every group. Automatic selection keeps the copy in the most deliberate location (Pictures, Documents, Desktop, other folders, Downloads last). Package contents (Final Cut, GarageBand, Photo Booth, virtual machines, disk images) and version-controlled working trees are not scanned. Trashing duplicates needs the user-file opt-in, and right before each move MacMaid re-reads the selected copy and a kept copy and stops if they are no longer byte-identical or if the "kept" copy is only a link to the selected one.
- **Large & Old Files** — read-only discovery of large user files; selected files move to Trash after the user-file opt-in. Cloud-only (dataless) files and files inside packages are not listed, and a file whose modification time cannot be read never counts as old.
- **Smart Downloads** — categorizes installers, archives, stale partial downloads and verified copies. A partial download is offered only once it is at least a day old, and a "copy" (`Report (1).pdf`) only when its original sits beside it with identical content. Only installers are pre-selected, and every move needs the user-file opt-in.
- **Browser Privacy** — separates disposable cache from cookies, sessions, history and other persistent site data. Only disposable cache can be selected.
- **Health & Doctor** — reports macOS capabilities, Full Disk Access limits and local APFS snapshots.
- **History & Recovery** — records operations and restores items still present in Trash. A restore is reviewed like any other operation, and only the exact item MacMaid moved there (same device and inode) is restored; a different file that later took the same Trash name is refused.
- **Settings** — English/Turkish UI, light/dark appearance, protected-path whitelist and update checks. Whitelist rules match regardless of letter case and of the `/tmp`, `/var`, `/etc` and `/System/Volumes/Data` aliases; relative rules and invalid patterns are refused. Only MacMaid release pages on github.com are opened.

## Safety model

MacMaid is deliberately conservative:

- Runs only as a normal user and refuses root/sudo.
- A scan is not authorization. Every mutation requires a fresh review plan.
- Review tokens are short-lived, plan-bound and single-use.
- Paths are revalidated immediately before execution.
- Symlinked ancestors are rejected for destructive operations.
- File deletions use descriptor-anchored `openat`/`unlinkat` operations.
- Trash moves use `renameatx_np` with `RENAME_EXCL`; existing Trash items are never overwritten.
- User files and application components move to Trash where recovery is meaningful.
- Protected paths, MacMaid configuration and audit logs are never cleanup candidates.
- Browser cookies, sessions, history and site data are never selected.
- A process graceful stop never escalates to SIGKILL automatically.
- The review shows the full target path, the reason and whether each item can be restored; a plan in which only some items are recoverable is labelled "Mixed". The opt-in sentence names what the plan does. Authorize & Execute is disabled for one second after a review opens, and neither Enter nor Space can trigger it.
- After an operation every skipped item and failure reason is shown; a run that changed nothing is never announced as completed.
- Inaccessible or incomplete scans are surfaced and cannot be used for cleanup.

If safety cannot be proven, the operation is skipped or rejected.

## Verification

```sh
make check
```

This runs:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Build the application bundle and DMG with:

```sh
make build-app
make dmg
```

### Sandboxed offline test run

```sh
./scripts/test-sandboxed.sh
```

The harness compiles every workspace test target with `cargo test --no-run --offline` (nothing is
fetched and nothing runs in that phase), discovers the test executables from cargo's artifact
messages instead of globbing stale binaries, and then runs each of them under `sandbox-exec` with
a disposable `HOME` and `TMPDIR` below `build/test-sandbox/`. Inside that sandbox all network
access, every write outside the fixture and every signal to a process outside the sandbox are
denied, so scanning, review, Trash moves, restore and process control are exercised against fixture
data and test-owned processes only. Doctests run inside the same boundary.

Every run first probes that writes outside the fixture, outbound connections and signals to
outside processes are rejected (`--skip-self-check` skips the probes). `--keep` keeps the fixture
for inspection, and arguments after `--` are
forwarded to every test executable (for example `./scripts/test-sandboxed.sh -- --nocapture`).

`./scripts/test-sandboxed.sh` is defense in depth, not a substitute for the product's review,
token and path-revalidation checks.

## Network boundary

Scanning, analysis and cleanup are local. Update checks contact the GitHub releases API, and
opening the release page hands a URL to `open`; both happen only when you start them from Settings
or with the manual update shortcut. MacMaid does not claim a zero-network or zero-telemetry
certification.

## Configuration and data

- Preferences and whitelist: `~/.config/macmaid/`
- Operation history: `~/Library/Logs/MacMaid/operations.jsonl`
- Trash moves: `~/.Trash`

Remove the local application with `./uninstall.sh`. Add `--purge-data` to remove preferences, whitelist and history after confirmation.

## Support

- **Bugs:** open a GitHub issue using the bug template.
- **Security:** report privately through [GitHub Security Advisories](https://github.com/DevOpen-io/MacMaid/security/advisories/new). Do not publish a destructive-path bypass publicly.

## License

MIT
