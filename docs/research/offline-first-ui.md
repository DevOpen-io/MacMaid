# Offline-first desktop UX: competitor notes and what MacMaid implemented

Status: research note. It records what was verified in public product documentation and separates
those facts from MacMaid proposals and from the small subset that is actually implemented. It is
not a competitive audit, a security certification, or a claim that MacMaid is network-free.

## Method and limits

- Only public upstream documentation was read: product README, FAQ, official help and privacy
  pages. No competitor application was installed, launched or measured.
- Sources are moving `main`/`master` branches and live help pages; nothing is pinned to a tag.
- Network behaviour, telemetry and sandbox guarantees of the referenced products were not
  independently observed. Claims about them here are quotes from documentation, not measurements.

## Verified documentation facts

| Product | Documentation claim | Source |
| --- | --- | --- |
| Pearcleaner | List/grid views, search exclusions, theme support, app uninstall; Full Disk Access and a privileged helper for system folders; Sentinel automation when apps are trashed | [README](https://github.com/alienator88/Pearcleaner/blob/main/README.md) |
| Czkawka / Krokiet | States it does not use internet access or collect user information/statistics; a "reference folder" is protected from deletion and comparison | [README](https://github.com/qarmin/czkawka/blob/master/README.md), [FAQ — reference paths](https://github.com/qarmin/czkawka/blob/master/instructions/FAQ.md#reference-paths--reference-folders) |
| Czkawka / Krokiet | Cancellation can wait for the current file operation; permission errors are reported while scanning continues | [FAQ](https://github.com/qarmin/czkawka/blob/master/instructions/FAQ.md) |
| CleanMyMac | Uninstall help describes a scan summary, a sortable detail list (size, name, last opened) and related files behind expansion; the App Store edition cannot remove some app binaries | [Uninstall guide](https://macpaw.com/support/cleanmymac/knowledgebase/uninstaller) |
| CleanMyMac | Privacy policy describes crash/error reporting and analytics settings, so local cleanup does not imply a zero-network product | [Privacy policy](https://macpaw.com/legal/cleanmymac-privacy-policy) |
| OnyX | One interface for maintenance, cache cleaning, uninstall and system parameters, with a build per macOS major version | [OnyX](https://www.titanium-software.fr/en/onyx.html) |

Licensing differs per project and is not interchangeable: Pearcleaner's
[LICENSE.md](https://github.com/alienator88/Pearcleaner/blob/main/LICENSE.md) is Apache 2.0 plus
Commons Clause, Czkawka's [core](https://github.com/qarmin/czkawka/blob/master/czkawka_core/README.md)
is MIT while its [Krokiet](https://github.com/qarmin/czkawka/blob/master/krokiet/README.md)
frontend is GPL-3.0-only with CC BY 4.0 icons, and the CleanMyMac/OnyX product pages grant no code
or asset reuse. Nothing from these projects was copied into MacMaid.

## Proposals (not implemented)

- A per-view "completed / incomplete / access denied / cancelled" scan status model with
  expandable error detail. This needs a core status type first.
- Explicit "app / generated component / user data" grouping in App Uninstaller review.
- Real staged progress and honest "cancel requested" versus "cancelled" wording from core.
- A reference-folder abstraction. Rejected in favour of a narrower in-group kept-copy label.
- Any privileged helper, root escalation, automatic cleanup, permanent-delete fallback after a
  failed Trash move, or system-tuning panel. These conflict with the MacMaid safety contract.

## Implemented in this change

- Settings shows a local-processing notice: scans and cleanup run locally, while update checks and
  opening the release page need network access and only run when the user starts them. No absolute
  zero-network claim is made, and the wording is translated through `translate()` for English and
  Turkish.
- Duplicate Finder marks an unselected copy as "Kept copy" / "Korunacak kopya" while another copy
  in the same group is selected for removal. It never calls that copy the original or the best one,
  and it does not change selection rules or the core per-group surviving-copy check.
- `scripts/test-sandboxed.sh` runs the whole workspace test suite with `cargo test --no-run
  --offline` and then executes the discovered test binaries under `sandbox-exec`, with `HOME` and
  `TMPDIR` in a disposable fixture, network denied and writes outside the fixture denied.
- `crates/macmaid-core/tests/download_lifecycle_tests.rs` covers an isolated disposable download
  through scan, cancelled review, reviewed Trash move with audit record, restore with byte
  verification, and restore collision refusal.

## Open questions

- Update checks still call the GitHub releases API through `/usr/bin/curl`; the check is manual
  (Settings button or the manual update shortcut), but there is no full inventory of every
  subprocess that may touch the network.
- No App Sandbox or TCC/FDA conformance work was done; the sandboxed test harness is a development
  boundary, not a shipping sandbox entitlement.
