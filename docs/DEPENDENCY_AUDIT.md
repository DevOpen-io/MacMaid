# Dependency and future-compatibility audit

Audited at `feat/phase4-hardening` before the v0.26.0 pull request. Tools: `cargo audit 0.23.0`
with the RustSec database fetched on 2026-12-07, `cargo tree`, and `cargo report
future-incompatibilities`.

## Applied updates

| Crate | Before | After | Advisory |
| --- | --- | --- | --- |
| `serde_json` | 1.0.154 | 1.0.157 | RUSTSEC-2026-0650 (stack overflow parsing `Value`), RUSTSEC-2026-0649 (`RawValue` validation) |
| `url` | 2.5.8 | 2.5.9 | RUSTSEC-2026-0592 (stack overflow in `Url::origin`) |
| `form_urlencoded` | 1.2.2 | 1.2.3 | pulled by the `url` update |

Both are patch-level updates within the already declared ranges. `cargo test --workspace
--locked` passes with them. No egui, eframe, wgpu or winit upgrade was made.

`unicode-normalization` 0.1 is the only added dependency in Phase 4.2. It is maintained, has no
RustSec advisory, and is used only for NFC normalization on the protection (deny) side. It does not
participate in allow-root matching.

## Remaining `cargo audit` result

`cargo audit` still exits non-zero because two high-severity advisories remain in the lockfile:

| Advisory | Crate | Chain | Affects macOS build? |
| --- | --- | --- | --- |
| RUSTSEC-2026-0194, RUSTSEC-2026-0195 | `quick-xml` 0.30.0 | `eframe` → `egui-winit` → `accesskit_winit` → `accesskit_unix` → `atspi`/`zbus` → `zbus_xml` → `quick-xml` | **No.** The whole chain is behind `cfg(target_os = "linux")`; `cargo tree -i quick-xml@0.30.0` prints nothing for the macOS target. The two 0.41/0.42 versions used on other paths are not the vulnerable one. |

Fixing it requires upgrading `accesskit_unix`/`zbus` through a newer eframe/egui. That is a
breaking graphics-stack upgrade and was deliberately not attempted for a non-macOS advisory. It
is tracked upstream in accesskit (Linux accessibility) and will resolve when eframe advances.

Warnings that are not vulnerabilities:

- `chrono`, `paste`, `ttf-parser`, `zbus_names`, `zvariant`, `zvariant_derive` are marked
  unmaintained by RustSec with no fixed upgrade. `chrono` and `ttf-parser` are current stable
  releases; replacing them would be a dependency migration, not a patch.
- `async-executor` and `pin-project-lite` are yanked versions in the lockfile. The yank was not a
  security response; both are Linux/accessibility-path dependencies. `cargo update` would move
  them only with an eframe upgrade.
- `cargo tree -d` shows the expected `bitflags` 1.x/2.x and `objc2-app-kit` duplicates from
  winit/accesskit/eframe. MacMaid does not add a second copy of any of its own dependencies.

Reproduce with:

```sh
cargo install cargo-audit --locked
cargo audit --file Cargo.lock
```

## `block v0.1.6` future incompatibility

```
block v0.1.6
├── metal v0.31.0
│   └── wgpu-hal v24.0.4
│       ├── wgpu v24.0.5
│       │   ├── eframe v0.31.1
│       │   └── egui-wgpu v0.31.1
│       └── wgpu-core v24.0.5
└── wgpu-hal v24.0.4
```

Diagnostic (`cargo report future-incompatibilities --id 7`):

```
static of uninhabited type
  --> block-0.1.6/src/lib.rs:64:5
64 |     static _NSConcreteStackBlock: Class;
   = warning: this was previously accepted by the compiler but is being phased out;
     it will become a hard error in a future release
   = note: see issue #74840
```

Status:

- The warning is emitted by the current stable compiler (1.100) and by the declared Rust 1.88
  minimum. The workspace compiles and all tests pass with it.
- `block` is deprecated by its author; the fix is in `objc2`/`block2`, which `wgpu` must adopt.
  There is no safe patch-level update: the fix arrives with a newer `wgpu`/`eframe` line.
- It is not resolved by adding a `[patch]` for `block`: the crate is unused by MacMaid directly,
  and an out-of-tree replacement would have to match metal's ABI expectations.
- Upstream tracking: rust-lang/rust#74840 (the lint) and the wgpu/metal dependency update.
  Re-check after any intentional eframe upgrade.

## Decision

Do not upgrade the graphics stack to silence a warning or a Linux-only advisory. The applicable
macOS advisories are fixed, the lockfile is committed, and the remaining items are documented with
their exact chains so the next eframe upgrade can close them.

## Minimum Rust correction (2026-12-07)

The earlier `rust-version = "1.87"` claim was not actually enforceable with the committed graph:
`plist` 1.10.3 and `time` 0.3.47 require Rust 1.88, `icu` 2.4 requires 1.88, and `uuid` 1.29
requires 1.89. A stale local target cache masked this; the new CI job caught it.

The graph was kept on current `plist`/`time`/`icu` (needed for the quick-xml security fixes), and
`uuid` was pinned to 1.26.1 (Rust 1.85 floor). The declared minimum is now **1.88**, verified by a
clean-target `cargo check --workspace --all-targets --locked` on 1.88.0 in CI. Returning to 1.87
would require downgrading `plist` to 1.8 and reintroducing quick-xml 0.38, which is affected by
RUSTSEC-2026-0194/-0195; that trade was rejected.
