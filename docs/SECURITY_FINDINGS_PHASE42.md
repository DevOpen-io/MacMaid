# Phase 4.2 security findings matrix (F1–F17)

Scope: PR #41 / `feat/phase4-hardening`, v0.26.0. “Same-UID” means a process running as the same
macOS user as MacMaid; no macOS product can protect local files or its own binary from that user
without a separate privilege boundary.

| ID | Sev | Classification | Evidence / code | Regression test |
| --- | --- | --- | --- | --- |
| F1 | P2 | **FIXED** | Staging captures `TargetIdentity` per path; `OperationService` compares it after token consumption and before mutation; cleaner functions receive the same identity (`operations.rs`, `cleaner.rs`, `fs_ops.rs`). | `a_reviewed_path_replaced_after_review_is_not_deleted`, `a_reviewed_file_replaced_after_review_is_not_moved_to_trash`, mutation check disables `verify_staged_identities` and both fail. |
| F2 | P2 | **FIXED (with documented residual)** | `remove_children_of_directory` opens the root with no-follow descriptors, compares the opened identity with the reviewed identity, enumerates and unlinks through that fd, then reopens the path to detect a root renamed during execution. A rename after the open cannot redirect the walk; it keeps describing the reviewed object. | `a_cleaner_root_replaced_after_review_does_not_enumerate_the_replacement`; `a_simulated_replacement_of_the_opened_root...`; F2 test fails if the identity check is removed. |
| F3 | P3 | **FIXED** | `brew_executable()` resolves only the two fixed prefixes, rejects a symlink unless it stays inside that prefix, and rejects non-executables (`system.rs`); cask uninstall/ownership use it (`apps.rs`, `operations.rs`). | `a_pinned_executable_accepts_the_standard_intel_symlink_layout` covers the Intel layout and a prefix-escaping link. |
| F4 | P3 | **FIXED** | `socket_accepts` requires a real socket and refuses a symlink; Docker CLI comes only from fixed paths whose resolved target stays in an expected prefix (`container_runtimes.rs`). | `the_system_probe_targets_the_runtime_socket_explicitly` (symlink socket refused), `a_docker_symlink_must_resolve_inside_an_expected_prefix`. |
| F5 | P3 | **FIXED** | `log_trash_intent` appends original path, destination and identity before the rename; a failed intent refuses the move. A failed completion record makes the operation fail, not succeed. History reconciles a pending intent only when destination identity matches (`reporting.rs`, `cleaner.rs`, `recovery.rs`). | `a_trash_move_is_refused_when_the_restore_intent_cannot_be_written`, `a_pending_intent_after_an_interrupted_move_is_restorable_only_with_matching_identity`. |
| F6 | P3 | **FIXED** | A history record without `trash_identity` is not restorable (`recovery.rs`). | `a_legacy_history_record_without_identity_is_not_restorable`; mutation re-enabling acceptance fails it. |
| F7 | P3 | **FIXED** | `read_history` calls `ensure_audit_safe` and opens with `O_NOFOLLOW`; a symlinked/foreign log is rejected (`reporting.rs`). | `a_symlinked_history_log_is_never_read`. |
| F8 | P3 | **FIXED** | Protection text normalizes to NFC on both rule and candidate before case folding (`config.rs`). Normalization widens protection only; allow-root matching is unchanged. | `a_decomposed_name_is_still_protected_by_a_composed_whitelist_rule`; mutation removing NFC fails it. |
| F9 | P3 | **FIXED (controller level)** | A native close request during `review_modal.is_executing`/`active_operation_scope` sends `CancelClose`, records a pending close, and closes only after `OperationFinished` has finalized the report/audit. This cannot protect against SIGKILL, power loss or OS crash. | `a_close_request_is_cancelled_while_an_operation_is_mutating_the_disk`, `a_close_request_is_allowed_once_no_operation_is_running`. |
| F10 | P3 | **FIXED (with documented non-atomicity)** | Regular files are re-measured immediately before `unlinkat`; a changed device/inode/owner/kind is refused. Post-conditions accept only `ENOENT`; EACCES is an error, not success. The recheck/unlink pair is not atomic and the code says so. | `a_simulated_file_replacement_before_unlink_is_refused`, `a_permission_denied_post_condition_is_not_reported_as_success`. |
| F11 | P3 | **FIXED** | `ManualCacheFallback` is always refused at the cleaner boundary; the unreachable manual recursive engine was removed. | `a_manual_cache_fallback_is_never_supported`. |
| F12 | P3 latent | **ACCEPTED RESIDUAL RISK** | No scanner emits `ManualOnly` or forges risk; the desktop UI never supplies `CleanupItem`s. Current scanners assign the risk themselves and `cleanup_plan` additionally forces opt-in for Trash operations. A core caller constructing a forged item is outside the product boundary. | No product path; `a_manual_cache_fallback_is_never_supported` closes the only risky action. |
| F14 | INFO | **ACCEPTED RESIDUAL RISK** | Audit JSONL is unauthenticated. A same-UID attacker can rewrite it; restore still requires a matching Trash identity and explicit user authorization. Authenticity needs an OS keychain/outside-user secret, not another file next to the log. | N/A (documented boundary). |
| F15 | INFO | **ACCEPTED RESIDUAL RISK** | Config/audit writes validate the parent, then open/rename by path; a same-UID parent swap remains possible. File writes stay no-follow/atomic and 0600. Descriptor-relative atomic rename would be a larger refactor with no protection against a same-UID owner of the parent. | N/A (documented boundary). |
| F16 | INFO | **FIXED** | Recursive cleanup refuses `.app`, `.bundle`, `.framework`, `.keychain` and managed-library components both as the root and as a nested entry (`safety.rs`, `fs_ops.rs`, `cleaner.rs`). | `a_package_bundle_inside_a_cache_root_is_not_entered`. |
| F17 | INFO | **FIXED / documented limitation** | `EXDEV` returns a cross-volume message and never falls back to permanent deletion. Per-volume `.Trashes` is still not implemented. | `a_cross_volume_trash_move_explains_the_refusal_instead_of_deleting`. |

## Residual boundaries

1. **Unlink/rmdir are not atomic with a preceding identity lookup.** A replacement in the exact
   syscall gap can still win. Descriptor anchoring removes mutable-path redirection, not every
   scheduler interleaving.
2. **Same-UID control of local state.** F12, F14 and F15 remain within that boundary. The app does
   not claim audit authenticity or sandbox isolation from a process running as the same user.
3. **A root renamed after the descriptor is opened** keeps the walk on the reviewed object and is
   reported as a partial/failed result by the post-walk check; it cannot cause deletion of the
   replacement.
4. **Manual GUI smoke, real Intel/Ventura and notarization** are human/hardware tasks; see
   `MANUAL_SMOKE_TEST.md`.

## Mutation proof performed

- Removing the staged identity check made both F1 tests delete/move the replacement → restored.
- Removing the file identity recheck made the F10 test delete the reviewed file → restored.
- Re-enabling legacy identity acceptance made the F6 restore test fail → restored.
- Removing NFC normalization made the F8 whitelist test fail → restored.

Temporary mutations were never committed.
