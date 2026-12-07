# MacMaid security model

MacMaid is destructive software. A cleanup candidate is never sufficient authorization to delete a path.

## Reporting a vulnerability

Do not open a public issue for a security problem. Report it through [GitHub Security Advisories](https://github.com/DevOpen-io/MacMaid/security/advisories/new).

Include:

- MacMaid version (visible in the sidebar)
- macOS version and architecture
- a description of the impact
- the smallest reproduction you can provide

Supported versions: the latest release. Fixes land on `main` and ship in the next release.

## Execution invariants

MacMaid enforces the following gates:

1. The desktop application refuses to run as root.
2. Every mutation is staged as an exact review plan before execution.
3. Review tokens are signed, plan-bound, time-limited and single-use.
4. The token and typed operation are stored together in core; the UI cannot substitute another action.
5. The reviewed target's `(device, inode, owner, type)` is captured when the plan is staged and compared again at the opened descriptor before the first mutation, so a path renamed aside and recreated cannot substitute an unreviewed object. Recursive cleanup enumerates and deletes relative to that pinned descriptor and reopens the path afterwards to detect a root renamed during the walk. Unlink/rmdir and their preceding identity lookup are still separate system calls; this narrows the replacement window but is not claimed as atomic.
6. Symlinked ancestors and non-user-owned targets are rejected.
7. File deletion traverses with no-follow directory descriptors; a regular file is re-measured immediately before `unlinkat`, and only `ENOENT` proves removal (EACCES is an error, never success).
8. Trash moves use `renameatx_np` with `RENAME_EXCL`. A durable `trash-intent` record (original path, destination, identity) is appended before the rename; if the completion record fails, the operation reports failure and History can verify/restore from the intent. A cross-volume `EXDEV` is refused with an explanation and never becomes permanent deletion.
9. Source/destination identity is verified after a move, and a pending intent is reconciled only when the destination identity still matches.
10. Failures and skipped targets are written to the audit log.

## Protected scopes

The following are never generic deletion targets:

- `/`, `/System`, `/Library`, `/Applications`, `/Users`, `/Volumes`
- `/bin`, `/sbin`, `/usr`, `/etc`, `/var`, `/private`
- the current user's home directory itself
- `~/Desktop`, `~/Documents`, `~/Downloads`, `~/Library`, `~/Applications` as whole directories
- `~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.config`, `~/.kube`, `~/.docker`, `~/.azure`, `~/.gcloud`, `~/.terraform.d`, `~/.password-store`, `~/.local/share`, `~/.1password`, `~/.bitwarden`, `~/.netrc`, `~/.npmrc`, `~/.pypirc`, `~/.git-credentials`, `~/.gitconfig`, `~/.vault-token`
- shell history and profiles (`~/.zsh_history`, `~/.bash_history`, `~/.zshrc`, `~/.bashrc`, `~/.bash_profile`, `~/.profile`), `~/.android` (debug keystore), Cargo, Gradle and Maven credentials
- wallet, VM and model stores: `~/.electrum`, `~/.bitcoin`, `~/.ethereum`, `~/.monero`, `~/.lima`, `~/.colima`, `~/.orbstack`, `~/.minikube`, `~/.ollama`
- `~/.config/macmaid` and `~/Library/Logs/MacMaid`
- arbitrary Application Support, Preferences, Containers, credentials or system databases
- packages and managed libraries, and anything inside them: `.app`, photo/music/TV/Aperture/iMovie libraries, `.fcpbundle`, `.logicx`, `.band`, Lightroom data, `.bundle`, `.framework`, `.plugin`, `.kext`, keychains, `.sparsebundle`, `.sparseimage`, `.backupbundle`, `.pvm`, `.vmwarevm`, `.utm`, `.vbox`, Xcode archives/projects/workspaces/playgrounds, `.rtfd`, Pages/Numbers/Keynote packages, DEVONthink and Scrivener packages, "Photo Booth Library" and "VirtualBox VMs"

Protection comparisons ignore letter case (APFS is case-insensitive) and normalize composed/decomposed Unicode spellings to NFC on both sides. This widening applies only to protection; allow-root matching stays exact, so a differently cased or normalized spelling can only be refused, never admitted. An ancestor that cannot be inspected (for example a permission error) fails closed.
- browser cookies, sessions, history, IndexedDB, local storage, logins and other persistent site data
- iCloud dataless placeholders and non-UTF-8 or dangling-symlink paths

Additional rules:

- RemoveChildren cleanup roots must be user-owned real directories.
- A recursive cleanup blocks mutation of the whole item before deleting anything when its preflight observes a whitelist-protected entry inside it, including a rule that matches only a nested descendant. The preflight is point-in-time: filesystem or policy changes after the walk are not covered by that guarantee.
- Disk Analyzer never permanently deletes. Selected user items move to Trash.
- `.app`, Photo libraries and protected Library content are not analyzer trash targets. A recursive cache cleanup also refuses to enter a `.app`, `.bundle`, `.framework`, `.keychain` or managed-library component, and such a package is never a recursive root.
- Homebrew is resolved only from `/opt/homebrew/bin/brew` and `/usr/local/bin/brew`; `PATH` is never consulted for a manager action. The standard Intel layout where `/usr/local/bin/brew` is a symlink inside `/usr/local` is accepted; a link escaping its prefix is refused. The Docker CLI is resolved from fixed install locations whose resolved target stays in an expected prefix, and a symlinked runtime socket is never connected.
- The History reader opens the audit log with `O_NOFOLLOW` and refuses a symlinked log; the log stays user-owned and mode 0600.
- Application removal requires proven ownership: a Homebrew cask that declares the installed `.app` artifact, an App Store bundle with its receipt, or an unmanaged user-owned bundle. A pkg-owned or unverified bundle is refused.
- A manager-owned bundle is removed only by its manager command (`brew uninstall --cask <token>`), never by raw recursive deletion, and a failed manager command never falls back to the Trash.
- Every application removal is a reviewed plan with a single-use token; execution re-verifies ownership, running state, bundle identity and each component path, and a running application is never removed.
- User data is never removed with an application.
- Project artifacts need a known name **and** a project marker at execution time; `build/` and `dist/` additionally need evidence that the owning tool generated them.
- Developer cache sections must still match a current recognized section at execution time. Poetry virtual environments are never part of a section.
- Every Smart Clean item is revalidated against the rule of the scanner that produced it, at staging and again at execution. `brew cleanup` from `/opt/homebrew/bin` or `/usr/local/bin` is the only command it can run.
- Emptying the Trash lists each Trash entry in the review and deletes only those entries. It is refused in any batch that also moves items to the Trash, and `~/.Trash` is never emptied wholesale.
- Duplicate cleanup requires at least one surviving copy in every group. Right before any move the selected copies and a kept copy are re-hashed; the kept copy must be a regular, non-symlinked file on a different inode with the group's size and hash.
- Duplicate, Large Files, Downloads and analyzer moves are user-file operations and need an explicit opt-in.
- Browser cleanup accepts only exact disposable-cache paths discovered by the inspector.

## Process safety

- Root-owned and protected processes are refused.
- Graceful stop sends SIGTERM only and never escalates to SIGKILL.
- Force stop is a separate review with SIGKILL.
- Process identity is bound to PID plus kernel start time to detect PID reuse.
- Process ownership must be verifiable; missing metadata fails closed.
- Process running checks use exact `sysinfo` process name and `.app/Contents/` executable path matching instead of broad `pgrep -f` pattern matching, and critical macOS daemons (`ssh-agent`, `gpg-agent`, `securityd`, `trustd`, `cfprefsd`, `mds`, `cloudd`, etc.) are always protected.

## Symlink, duplicate and audit guards

- Config directories, audit logs, and `~/.Trash` are validated using `symlink_metadata` so dangling symlinks fail closed.
- Duplicate hashing opens files with `O_NOFOLLOW`, reads fixed prefixes cleanly, skips iCloud dataless placeholders, and enforces `Config` protection rules before returning candidates.

## Snapshot safety

Time Machine thinning is a separate high-risk command. It requires explicit review and an additional opt-in, and it does not start unless its audit record can be written. MacMaid does not delete APFS snapshot files directly and does not claim requested bytes as reclaimed; it records the observed filesystem free-space delta separately.

## Recovery

Restore is staged and reviewed like any other operation. It accepts only a user-owned item currently inside `~/.Trash` whose device and inode match the ones recorded when MacMaid moved it there. A record without an identity cannot prove which object it describes, so it is shown as not restorable instead of being accepted. The destination must be below the current user's home, have an existing user-owned parent, contain no symlinked ancestor and not already exist. Restore uses exclusive rename and verifies inode identity.

## Audit logging

Destructive operations append JSON Lines to:

```text
~/Library/Logs/MacMaid/operations.jsonl
```

The log directory and file must be user-owned regular paths. The file is opened with no-follow semantics and permission `0600`.

## Known limitation

No third-party cleaner can prove the semantics of every application's private cache. An application may store important data in a path it calls a cache. Review targets, keep backups and add a whitelist rule for data you cannot regenerate.
