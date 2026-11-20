# MacMaid fallback policy

Fallbacks are not permission to delete more aggressively. The order is:

1. **Owning manager or native macOS operation**
2. **A narrower reviewed operation with an independent review token**
3. **Skip / fail closed**

A failed manager command never becomes an arbitrary recursive deletion.

## Implemented behavior

| Area | Primary | Fallback | Decision |
|---|---|---|---|
| Application removal | No supported route proves which package manager owns a bundle | None | Fail closed. Automated uninstall is refused before any manager command or Trash move, so a manager-owned bundle is never trashed and an unmanaged bundle never receives a guessed manager command. |
| Application leftovers | Exact paths derived from `CFBundleIdentifier` | None | Read-only inspection. Component removal is refused together with the bundle, and user data is never touched. |
| Developer caches | Known generated-cache root for the owning tool | None | Path must still match a currently discovered cache section. |
| Project artifacts | Move known generated artifact to Trash | None | A valid project marker and artifact name must still exist at execution. |
| Browser cache | Remove disposable cache descendants | None | Exact path must still match the current browser-cache inventory. Persistent site data is excluded. |
| User file cleanup | Move selected file to Trash | None | Ownership, home scope, symlink ancestors and duplicate-group preservation are rechecked. |
| Trash recovery | Exclusive restore from `~/.Trash` | None | Existing destination is never overwritten. |
| Time Machine snapshots | `tmutil thinlocalsnapshots` after explicit review | None | MacMaid does not delete APFS snapshot files directly. |
| Process control | SIGTERM with PID/start-time/executable identity checks | Separate SIGKILL review | SIGTERM never escalates automatically. |

## Rules for future fallbacks

Before a narrower fallback is added, it must prove all of the following:

- the owning manager is unavailable or failed;
- the fallback root is a fixed, user-owned, non-symlinked cache location;
- the fallback cannot remove user state, installed tools, credentials or manager metadata;
- every child is revalidated immediately before removal;
- the fallback has its own review plan and explicit opt-in;
- non-interactive execution cannot enable it;
- a regression test proves that skipping the safety check makes the test fail.
