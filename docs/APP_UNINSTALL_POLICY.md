# MacMaid — Application Removal Policy

Version 0.23.0 replaced the read-only App Uninstaller with an evidence-based removal route.
This document is the normative description of that policy.

## Ownership is proven, never guessed

`AppOwnership` is established during the application scan and re-established before a plan is
staged and again before it executes.

| Evidence | Ownership | Route |
|---|---|---|
| `Contents/_MASReceipt/receipt` exists | `AppStore` | bundle + selected leftovers move to Trash |
| `brew list --cask --json=v2` declares this exact `.app` artifact, or `brew info --cask --json=v2 <token>` does | `Homebrew { token }` | `brew uninstall --cask <token>` |
| `pkgutil --file-info <bundle>` reports a `pkgid` | `Package { id }` | **refused**, the owning package is named |
| no manager or receipt claims the bundle, and the `pkgutil` query ran | `Unmanaged` | bundle + selected leftovers move to Trash |
| the `pkgutil` query could not run | `Unknown` | **refused** |

A cask name that merely resembles the app name is not proof. The manager must declare the exact
artifact, and the artifact map comes from the installed-cask listing so a token such as `iterm2`
can still own `iTerm.app`.

## What never happens

- A manager-owned bundle is never removed by raw recursive deletion.
- A failed `brew uninstall` never falls back to moving the bundle to the Trash.
- A pkg-owned bundle is never removed behind the package manager's back; macOS has no supported
  uninstall for a pkg receipt.
- A running application is never removed (checked at scan, staging and execution).
- An unverified ownership is never removed.

## Review and execution

- `OperationService::stage_uninstall` validates the bundle (`/Applications` or `~/Applications`,
  user-owned, not a symlink, bundle ID unchanged) and every selected component (allowed
  `~/Library` subdirectory, user-owned, no symlinked ancestors) before a review plan exists.
- The review plan lists the bundle and each selected leftover with its own action, risk and
  reversibility. Homebrew plans are permanent; Trash plans are recoverable. User-data leftovers
  require explicit opt-in.
- The plan is bound to a single-use token; execution consumes it and then re-verifies ownership,
  running state, bundle identity and every path.
- Homebrew runs the manager command with a validated token (`[A-Za-z0-9._@+-]`), a 600 s timeout
  and no shell. The reviewed leftovers then move to the Trash exactly as listed.
- Trash removal uses the existing descriptor-anchored exclusive rename and post-condition checks
  and writes an audit record.

## Tests

- `crates/macmaid-core/tests/operations_tests.rs`: unmanaged bundle stages and moves to Trash,
  package-owned refusal names the package, an unverifiable Homebrew claim is refused, a fake
  bundle cannot be staged, direct `uninstall_app` refuses.
- `crates/macmaid-gui/tests/app_uninstall_gate_tests.rs`: the action is offered for unmanaged and
  Homebrew bundles, the Homebrew command is quoted, package/unverified/running bundles are
  disabled, and disabled actions stage nothing, in English and Turkish.
- `crates/macmaid-core/src/apps.rs` unit tests cover cask artifact matching, the installed-cask
  artifact map, pkgutil parsing and token validation.
