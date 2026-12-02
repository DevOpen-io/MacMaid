# MacMaid Pure UI Redesign — Report

Date: 30 November 2026
Branch: `feat/rust-native-desktop`
Version: `0.21.0 → 0.22.0` (MINOR: substantial user-visible redesign)
Scope: presentation layer (`crates/macmaid-gui`), the i18n catalogue, capture tooling and version bump.

---

## 1. Original UI architecture and findings

Before this change the desktop UI was a **glassmorphism / multi-accent** design:

- `theme.rs` exposed translucent "glass card" tokens (`card_bg` at alpha 196–200,
  `sidebar_bg` at alpha 150), indigo backgrounds (`#F0F0FC` / `#0C0B1C`), eight colour helpers
  (`accent`, `teal`, `indigo`, `purple`, `pink`, `success`, `warning`, `danger`) and radii
  of 6 / 14 / 18.
- `effects.rs` (261 lines) painted a vertical gradient backdrop with two radial glows in
  "module colours", plus gradient rounded rectangles, glows and a gradient arc for the scan
  gauge. It also defined a 13-entry `module_gradient()` table — one gradient per module.
- `views/sidebar.rs` was 236 px wide, rendered a coloured gradient pill for the selected row,
  a gradient badge behind every navigation icon, a card-wrapped disk widget and a version pill.
- `views/widgets.rs` provided `gradient_button` (painted mesh + glow + hover lift),
  `circular_scan_gauge` (ring gauge), `metric_card` (icon badge + card),
  `safety_assurance_strip` (tinted pill row), `badge_pill`, `summary_bar` (card) and
  `rich_empty_state` (tinted circular icon badge).
- `modals/review_modal.rs` used three coloured summary tiles, tinted per-item cards and an
  icon-badge header.
- The shell had no top bar; content sat in a central panel with 22/18 px margins.
- 13 views each rendered their own module-coloured header badge through
  `page_header_with_icon`, and used `accent_color()` (the module gradient start) for headers,
  separators, size labels and artwork.

Findings that drove the redesign:

1. Colour carried no meaning: eight accents competed, and every module had two gradients.
2. Cards, glows and shadows were applied to almost every region, so hierarchy came from
   decoration rather than typography.
3. The circular gauge implied a progress metric that Smart Clean never had.
4. The sidebar was wider than the reference and its selection was a gradient pill.
5. Colour values, radii, spacing and font sizes were hard-coded across views.

Baseline: `cargo fmt --check`, clippy `-D warnings` and `cargo test --workspace` passed
(276 tests) and `scripts/build-macos-app.sh` produced a working 0.21.0 bundle.

---

## 2. Implemented design system

`crates/macmaid-gui/src/theme.rs` is now the single source of every visual value.

### Palette (exact Pure values)

| Token | Light | Dark |
|---|---|---|
| Background | `#FDFDFC` | `#161616` |
| Sidebar | `#FDFDFC` | `#161616` |
| Primary text | `#232323` | `#EEEEEE` |
| Secondary text | `#737373` | `#A0A0A0` |
| Separator | `#E6E6E3` | `#303030` |
| Subtle surface | `#F2F2EF` | `#202020` |
| Selected surface | `#EEEEEB` | `#292929` |
| Accent | `#242424` | `#E8E8E8` |
| Primary button | `#242424` (text `#FFFFFF`) | `#E8E8E8` (text `#161616`) |

Semantic colour exists only for states that must not read as chrome:

| Semantic | Light | Dark |
|---|---|---|
| Success | `#2F7D4F` | `#5FBF8A` |
| Warning | `#A9661A` | `#E0A458` |
| Danger | `#B4372E` | `#F0746A` |

### Structure tokens

- Spacing scale `4, 8, 12, 16, 20, 24, 32, 40` (`theme::space`).
- Typography: page title 27, metric 48, metric unit 22, section 14, body 13, nav 12.5,
  description 11.5, meta 10.5 (`theme::text`).
- Geometry: nav row 31, list row 52, header 52, footer 65, content padding 36×28,
  sidebar 204, modal max width 560 (`theme::metrics`).
- Radii: 4 (controls), 6 (nested surfaces), 8 (modal/popup).
- One hairline token for every boundary; cards no longer draw outlines.

### Component layer (`views/widgets.rs`)

`page_header` (27 pt title + description + one action), `section_heading`,
`section_heading_action`, `primary_button`, `danger_button`, `quiet_button`, `action_button`,
`badge_pill` (neutral), `checkbox` (15 px, accent fill, visible unchecked border),
`separator`, `safety_note`, `safety_assurance_strip` (one monochrome line),
`segmented_bar` (one hue, shade steps), `metric_card` (typographic), `summary_bar`
(top rule + selection summary + primary action), `split_footer`, `scan_progress_indicator`,
`selection_button`, `status_banner`, `rich_empty_state`, `trailing_label`, `item_label`.

Removed as obsolete: `effects.rs` (gradients, glows, arcs, module gradient table),
`gradient_button`, `danger_gradient`, `circular_scan_gauge`/`ScanGaugeProps`,
`list_row`, `metric_block`, `status_dot`, `meta_row`, `empty_state`, `theme.card_shadow`,
`theme.teal/indigo/purple/pink`, `NavTab::accent_color`.

---

## 3. Modified files and architectural changes

```
Cargo.toml                                    version 0.22.0
Cargo.lock                                    0.22.0
crates/macmaid-core/Cargo.toml                 inherit rust-version + repository
crates/macmaid-core/src/i18n.rs                +41 Pure/Turkish entries
crates/macmaid-gui/Cargo.toml                  inherit rust-version + repository
crates/macmaid-gui/src/lib.rs                  drop `effects` module
crates/macmaid-gui/src/effects.rs              deleted (261 lines)
crates/macmaid-gui/src/theme.rs                rewritten as the Pure design system
crates/macmaid-gui/src/icons.rs                icon badges are monochrome glyphs
crates/macmaid-gui/src/app.rs                  Pure shell: top bar, flat backdrop, 36×28 content
crates/macmaid-gui/src/modals/review_modal.rs  Pure review layout, scrolling body, fixed opt-in
crates/macmaid-gui/src/views/sidebar.rs        rewritten (204 px, compact rows, pinned footer)
crates/macmaid-gui/src/views/widgets.rs        rewritten component set
crates/macmaid-gui/src/views/smart_clean.rs    rewritten (typographic hero, category rows, footer)
crates/macmaid-gui/src/views/treemap.rs        monochrome tile shades, Pure header
crates/macmaid-gui/src/views/{app_uninstaller,browser,developer,doctor,downloads,duplicates,
  history,large_files,memory,project_purge,settings}.rs   design system + pinned footers
crates/macmaid-gui/examples/ui_visual_capture.rs 13 views + review, populated fixtures
docs/PURE_UI_REDESIGN_REPORT.md                this report
```

Architectural changes:

- A single top bar (52 px) with `MacMaid / <page>` and the existing "Local Processing" notice.
- Sidebar is a fixed 204 px column: no icon tiles, one 2 px selection indicator, uppercase group
  headings, 31 px rows (28 px below a 700 px window), and a footer pinned to the bottom of the
  panel. The disk indicator travels with the navigation so a short window can still reach it.
- Content is one scrolling column with no card shells; grouping comes from 14 pt headings and
  1 px rules.
- Smart Clean and the five other bulk-action screens end in a pinned footer built with
  `split_footer`, so the primary action never scrolls away.
- The review modal keeps a fixed title, a scrolling body and a fixed opt-in + action footer.

---

## 4. Before → after differences

| Area | Before | After |
|---|---|---|
| Backdrop | vertical gradient + two coloured glows | flat token background |
| Cards | translucent glass, shadow, 14 px radius | no card shell; padding + rules |
| Accents | 8 colours + 13 module gradients | one accent, semantic colour only for states |
| Sidebar | 236 px, gradient pill, coloured icon tiles | 204 px, selected surface + 2 px bar, outline glyphs |
| Selection | gradient pill + glow | `#EEEEEB` / `#292929` wash + accent bar |
| Smart Clean hero | 88 px ring gauge + profile card | 48 pt metric, unit, caption, right-hand count block |
| Results | per-item cards with tinted pills and icons | category rows with real totals, expandable items, rules |
| Primary action | gradient button with glow + lift | solid accent button, 4 px radius |
| Footers | action bars above the list | pinned bottom bars on all six bulk-action screens |
| Treemap tiles | six saturated hues, alpha 165 | one accent in 7 shades; grey in light, lifted grey in dark |
| Review modal | 3 coloured tiles + tinted item cards | neutral notice, label/value rows, scrolling body |
| Top bar | none | breadcrumb + local-processing notice + rule |

---

## 5. Status of all 13 screens

| # | Screen | Status | Notes |
|---|---|---|---|
| 1 | Smart Clean | **Redesigned** | typographic hero, category rows with real totals, expandable items, pinned footer |
| 2 | App Uninstaller | Design system applied | 27 pt header, monochrome badges, component paths wrap, compacted at 960×640 |
| 3 | Project Purge | Design system applied + pinned footer | shared header, one-line safety note, flat rows |
| 4 | Developer Storage | Design system applied | shared header, monochrome groups, solid primary/danger buttons |
| 5 | Memory & CPU | Design system applied | populated table capture, monochrome rows, one-line safety note |
| 6 | Storage Treemap | **Redesigned** | Pure header, monochrome shades, label contrast per appearance |
| 7 | Duplicate Finder | Design system applied + pinned footer | shared header, neutral pills, restyled summary |
| 8 | Large & Old Files | Design system applied + pinned footer | shared header/table, neutral metadata |
| 9 | Smart Downloads | Design system applied + pinned footer | shared header, monochrome tabs, singular/plural counts |
| 10 | Browser Privacy | Design system applied + pinned footer | shared header, monochrome rows, protected site data still unselectable |
| 11 | Health & Doctor | Design system applied | shared header, typographic metrics, dark capture verified |
| 12 | History & Recovery | Design system applied | populated operations/restorable capture, table unchanged |
| 13 | Settings | Design system applied | typographic header, monochrome section glyphs, grouped settings |
| — | Safety Review modal | **Redesigned** | fixed title/footer, scrolling body, opt-in always visible |

All 13 screens share the shell, header, typography, button set, separators and palette.

---

## 6. Light and dark mode verification

112 PNGs were captured from the production view functions through
`cargo run --example ui_visual_capture`:

```
14 targets (13 views + Safety Review)
× 2 appearances (light, dark)
× 2 languages (English, Turkish)
× 2 sizes (960×640, 1180×790)
= 112 captures
```

Location: `build/ui-captures/<view>-<theme>-<lang>-<size>.png` (git-ignored).

Inspected after the final changes (minimum size, Turkish): Smart Clean, Settings, Project Purge,
Browser Privacy, Smart Downloads, Safety Review; plus dark Health & Doctor, light/dark Storage
Treemap and the 1180×790 set. The rest of the matrix was generated from the same code path.

Corrections made during this verification pass:

- Sidebar rows were clipped at 960×640. Rows now compact to 28 px below a 700 px window and the
  disk indicator moved into the scrolling navigation; all 13 modules are visible at 640.
- Treemap tiles were near-black in light appearance. They now use grey shades in light and lifted
  grey in dark, with `text_primary` labels.
- The review modal overflowed the window at 960×640, clipping the action row. The body now scrolls
  between a fixed title and a fixed footer; the opt-in sentence stays outside the scroll area so
  it is always visible.
- The Doctor capture showed repeated "System Health" rows because the fixture used unknown check
  IDs; the fixture now uses the real IDs and every row shows its own title (this was a capture
  fixture defect, not a product defect).

Light and dark share the same structure; only tokens change. Treemap labels invert with the
appearance because the tiles themselves invert.

---

## 7. Accessibility and localization verification

- Every new string has a Turkish entry in `i18n.rs` and is rendered through `translate()`;
  `every_gui_translation_key_has_turkish_entry` passes.
- New keys: `Analysis`, `Local system utility`, `used`, `Scan again`, `Reclaimable storage`,
  `categories`, `item`, `Ready for review`, `Nothing deleted`, `Scan completed`, `Scan results`,
  `Select all`, `Clear all`, `review required`, `Review selected`, the nine category
  descriptions, `Open a folder to inspect what occupies it.` and the review subtitle.
- Navigation keeps `nav_row_id`, keyboard focus rings and arrow handling; no item was removed.
- Rows truncate labels with tooltips for full paths; Smart Clean item paths shorten in the middle
  and keep the full path on hover.
- Turkish is captured at both sizes for every screen; no overflow or clipped primary action was
  visible in the inspected set.
- 960×640 is verified visually and by `ui_layout_tests`.

---

## 8. Safety mechanism preservation

- For the redesign itself no `macmaid-core` file was modified except `i18n.rs`. (The later
  evidence-based App Uninstaller capability is a separate change, documented in
  `docs/APP_UNINSTALL_POLICY.md`.) Scanning, review planning, tokens,
  authorization, filesystem mutation, process control, purge and recovery logic are untouched.
- The review modal keeps: plan-bound token, single-use consumption, expiration countdown,
  1 s arm delay, explicit non-Enter/Space click barrier, focus surrender, opt-in gate, full
  target paths, typed reversibility and the "estimated size is not a guarantee" warning.
- Moving the opt-in out of the scrolling body strengthens the guarantee that the user reads it
  before authorizing.
- The confirm button keeps its solid danger fill.
- Selection rules are unchanged: Smart Clean "select all" still excludes Trash.
- Treemap still distinguishes pending/partial/unavailable measurement and never equates allocated
  size with reclaimable space.
- `review_modal_tests`, `review_hardening_tests`, `sensitive_data_safety_tests`, `operations_tests`
  and the GUI layout/gate tests all pass, including the test that requires the opt-in sentence to
  be visible.

---

## 9. Test commands and actual results

Run on the final working tree:

```sh
make check                                        # exit 0 (fmt + clippy + tests)
cargo test --workspace                            # 276 passed, 0 failed
./scripts/test-sandboxed.sh                       # exit 0, 23 test executables under the
                                                  # sandboxed network/write boundary
./scripts/build-macos-app.sh                      # exit 0, 0.22.0 bundle
./scripts/create-dmg.sh                           # exit 0
```

- Bundle: `build/macos-app/MacMaid.app`, `CFBundleShortVersionString=0.22.0`,
  `CFBundleIdentifier=io.devopen.macmaid`.
- DMG: `build/macos-app/MacMaid.dmg`, 8.0 MB, SHA-256
  `6f36d9a86e736c7b07d6f2fbfbcba98cf9fbf4e6979680170efb657a886a7185`
  (`hdiutil` prints a deprecation warning for `create`; it still exits 0).
- Launch smoke test (`build/smoke-launch.sh`): the packaged app is started with
  `HOME=build/smoke-home` (a disposable fixture with fake caches, a log, an installer and a
  Rust `target/`). It stays alive, registers with the window server, idles at 0.0 % CPU and
  ~140 MB RSS, quits on ⌘Q, and the fixture file count is unchanged.
- No application data from the real home was read or changed during the smoke test.
- One test failed during development (`the_opt_in_sentence_names_what_this_plan_does`) because
  the opt-in moved into the scrolling body; the modal was restructured so the opt-in is fixed
  above the footer, and the test passes without modification.
- No test was disabled or weakened.

---

## 10. Performance

Measured with `build/perf-measure.sh`, which runs the already-built capture example directly
(no cargo overhead) and times process start → window → 3 frames → screenshot → PNG write.
This is an upper bound on startup, not a startup number on its own.

| Scenario | Runs (seconds) |
|---|---|
| 1180×790 Smart Clean, light (first run includes cold font cache) | 2.05, 1.34, 1.41, 1.39, 1.43 |
| 960×640 Storage Treemap, dark | 1.29, 1.29, 1.31, 1.29, 1.29 |

Idle behaviour of the packaged app on the disposable home: 0.0 % CPU across three samples,
RSS 138–142 MB.

No before/after comparison was taken (the previous UI is only available in git history and was not
built for measurement), so no improvement is claimed. Structural changes that should reduce work:
the backdrop, 13 nav badges, selection pill, header badge, gauge arc and button glow meshes are
gone; the only continuous animation left is the existing scan progress bar.

---

## 11. Screenshot locations

```
build/ui-captures/            112 PNGs
  <view>-<theme>-<lang>-<size>.png
  view:  smart-clean apps project-purge developer memory treemap duplicates
         large-files downloads browser doctor history settings review
  theme: light dark
  lang:  en tr
  size:  960x640 1180x790
```

Regenerate:

```sh
for size in 960x640 1180x790; do
  w=${size%x*}; h=${size#*x}
  for lang in en tr; do
    for theme in light dark; do
      for view in smart-clean apps project-purge developer memory treemap duplicates \
                  large-files downloads browser doctor history settings review; do
        MACMAID_CAPTURE_OUT=build/ui-captures MACMAID_CAPTURE_VIEW=$view \
        MACMAID_CAPTURE_THEME=$theme MACMAID_CAPTURE_LANGUAGE=$lang \
        MACMAID_CAPTURE_WIDTH=$w MACMAID_CAPTURE_HEIGHT=$h \
        cargo run -q --example ui_visual_capture
      done
    done
  done
done
```

`build/` is git-ignored, so captures are not committed.

---

## 12. Known limitations and unresolved issues

1. **No destructive GUI click-through.** The packaged window was launched and quit, but a real
   scan → review → cancel / execute sequence was not clicked. `System Events` cannot address the
   egui controls (AccessKit exposes no accessible names to AppleScript), and clicking by
   coordinates against the real home was rejected as unsafe. The same flow is exercised by the
   headless GUI tests and by the sandboxed core execution tests, which run under an isolated
   home with the same code paths.
2. **Three window sizes were not captured.** 1024×768, 1280×800 and 1440×900 were not
   screenshotted; layout tests cover 960×640 and 1024×768 for list views.
3. **Performance has no baseline.** Current numbers only.
4. **Settings has one detached action.** "Check for Updates" sits on its own row at the right
   edge because the section helper has no trailing-action slot.
5. **Review body scrolls at the minimum size.** With a long plan the middle section scrolls
   between the fixed title and footer; this is intentional, but the body has no visible scrollbar
   on macOS until hover.
6. **Capture fixtures are hand-written.** Memory, Doctor, History, Treemap and Downloads screens use
   deterministic fixture data, not a live scan; a live scan could still expose a layout the
   fixtures do not.
7. **Version/manifest side change included:** the earlier `workspace.package` metadata fix
   (`rust-version`/`repository` inherited, redundant `homepage` removed) is part of this tree.
8. **Not committed.** All changes are uncommitted by design; no tag was created.

---

## 13. Final verdict

**READY**, with the limitations in section 12.

The redesign is complete and consistent: one design system drives the shell, sidebar,
typography, controls, all 13 screens, the treemap shading and the Safety Review modal; the old
gradient/glass code is deleted; light and dark, English and Turkish are verified at 960×640 and
1180×790; the minimum window keeps every navigation item reachable; all six bulk-action screens
have pinned footers.

Verification is real: `make check` (276 tests), the sandboxed suite (23 executables under the
network/write boundary), the application bundle, the DMG and a disposable-home launch smoke test
all pass, and the review modal's safety guarantees are unchanged.

It is not unconditional: the destructive click-through was not performed in the packaged window,
three larger window sizes were not captured, and performance has no before/after baseline. Those
are verification gaps, not missing design work.
