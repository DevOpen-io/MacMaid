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
5. Targets are revalidated immediately before mutation.
6. Symlinked ancestors and non-user-owned targets are rejected.
7. File deletion traverses with no-follow directory descriptors.
8. Trash moves use `renameatx_np` with `RENAME_EXCL`.
9. Source/destination identity is verified after a move.
10. Failures and skipped targets are written to the audit log.

## Protected scopes

The following are never generic deletion targets:

- `/`, `/System`, `/Library`, `/Applications`, `/Users`, `/Volumes`
- `/bin`, `/sbin`, `/usr`, `/etc`, `/var`, `/private`
- the current user's home directory itself
- `~/Desktop`, `~/Documents`, `~/Downloads`, `~/Library`, `~/Applications` as whole directories
- `~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.config`, `~/.kube`, `~/.docker`, `~/.azure`, `~/.gcloud`, `~/.terraform.d`, `~/.password-store`, `~/.local/share/keyrings`, `~/.1password`, `~/.bitwarden`, `~/.netrc`, `~/.npmrc`, `~/.pypirc`, `~/.git-credentials`, `~/.vault-token`
- `~/.config/macmaid` and `~/Library/Logs/MacMaid`
- arbitrary Application Support, Preferences, Containers, `.app`, `.photoslibrary`, `.photolibrary`, `.musiclibrary`, `.tvlibrary`, `.bundle`, `.framework`, `.keychain`, `.keychain-db`, credentials or system databases
- browser cookies, sessions, history, IndexedDB, local storage, logins and other persistent site data
- iCloud dataless placeholders and non-UTF-8 or dangling-symlink paths

Additional rules:

- RemoveChildren cleanup roots must be user-owned real directories.
- A recursive cleanup blocks mutation of the whole item before deleting anything when its preflight observes a whitelist-protected entry inside it, including a rule that matches only a nested descendant. The preflight is point-in-time: filesystem or policy changes after the walk are not covered by that guarantee.
- Disk Analyzer never permanently deletes. Selected user items move to Trash.
- `.app`, Photo libraries and protected Library content are not analyzer trash targets.
- Application removal is refused while no supported route proves which package manager owns a bundle.
- Application bundles and their bundle-ID-derived components stay read-only in the App Uninstaller.
- User data is never removed with an application.
- Project artifacts need a known name **and** a project marker at execution time.
- Developer cache sections must still match a current recognized section at execution time.
- Duplicate cleanup requires at least one surviving copy in every group.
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

Time Machine thinning is a separate high-risk command. It requires explicit review and an additional opt-in. MacMaid does not delete APFS snapshot files directly and does not claim requested bytes as reclaimed; it records the observed filesystem free-space delta separately.

## Recovery

Restore accepts only a user-owned item currently inside `~/.Trash`. The destination must be below the current user's home, have an existing user-owned parent, contain no symlinked ancestor and not already exist. Restore uses exclusive rename and verifies inode identity.

## Audit logging

Destructive operations append JSON Lines to:

```text
~/Library/Logs/MacMaid/operations.jsonl
```

The log directory and file must be user-owned regular paths. The file is opened with no-follow semantics and permission `0600`.

## Known limitation

No third-party cleaner can prove the semantics of every application's private cache. An application may store important data in a path it calls a cache. Review targets, keep backups and add a whitelist rule for data you cannot regenerate.
