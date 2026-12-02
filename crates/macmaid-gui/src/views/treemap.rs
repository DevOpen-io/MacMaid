use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::treemap_cache::{TreemapListing, TreemapPatchOutcome, TreemapSessionCache};
use crate::treemap_layout::{
    compute_treemap_layout, TreemapCategory, TreemapRect, TREEMAP_MAX_RECTANGLES,
};
use crate::views::widgets::{
    card_frame, item_label, primary_button, quiet_button, scan_progress_indicator, trailing_label,
};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use macmaid_core::analyzer::{DirectoryEntry, EntryMeasurement, MeasurementState};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::operations::RemovedEntryRecord;
use macmaid_core::system::human_bytes;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Which kind of directory change the canvas is asked to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreemapListingPolicy {
    /// Ordinary navigation: reuse the listing this session already walked for the directory.
    ReuseSession,
    /// An explicit request: walk the directory again, so a manual refresh can never be served
    /// from the cache.
    RefreshFromDisk,
}

/// What the caller must do after the canvas was pointed at a directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum TreemapScanDecision {
    /// The canvas shows a listing this session had already walked; nothing needs to be scanned.
    Reused,
    /// The canvas is waiting for a walk of the directory it now shows.
    ScanRequired,
}

pub struct TreemapViewState {
    pub current_path: PathBuf,
    pub breadcrumbs: Vec<PathBuf>,
    /// The listing the canvas draws. It is shared with the session cache, so showing a directory
    /// this session already walked costs a pointer copy instead of a copy of its nodes.
    pub items: TreemapListing,
    pub is_scanning: bool,
    pub hovered_item: Option<TreemapRect>,
    /// The entry a click deliberately selected.
    ///
    /// The action card acts on this item and on nothing else: a hover ends the moment the pointer
    /// moves towards the card, so an action bound to it would disappear before it could be
    /// reached. Hovering stays a preview.
    pub pinned_item: Option<TreemapRect>,
    pub has_scanned: bool,
    /// Set when a completed operation or restore dropped the listing while the canvas was off
    /// screen. The directory has to be walked again the next time the canvas is shown, because the
    /// canvas no longer has anything trustworthy to draw.
    pub pending_refresh: bool,
}

impl Default for TreemapViewState {
    fn default() -> Self {
        let home = macmaid_core::safety::dirs_home().unwrap_or_else(|| PathBuf::from("."));
        Self {
            current_path: home.clone(),
            breadcrumbs: vec![home],
            items: TreemapListing::default(),
            is_scanning: false,
            hovered_item: None,
            pinned_item: None,
            has_scanned: false,
            pending_refresh: false,
        }
    }
}

impl TreemapViewState {
    /// Point the canvas at `path` and decide whether the caller must walk it.
    ///
    /// Changing directory drops the listing that belonged to the previous one — the hovered and
    /// the selected items belonged to it too — so a walk of the new directory can never be served
    /// under the previous breadcrumb, and a walk that fails leaves an empty canvas rather than the
    /// previous directory's data. Refreshing the directory that is already shown keeps its listing
    /// on screen while the walk runs.
    ///
    /// Pointing the canvas at a directory settles any entry-time refresh: the caller decided what
    /// the canvas shows, so a later entry has nothing left to resume.
    pub fn open_directory(
        &mut self,
        cache: &mut TreemapSessionCache,
        path: PathBuf,
        policy: TreemapListingPolicy,
    ) -> TreemapScanDecision {
        self.pending_refresh = false;
        self.focus(path.clone());
        if policy == TreemapListingPolicy::ReuseSession {
            if let Some(listing) = cache.get(&path) {
                self.show_listing(listing);
                return TreemapScanDecision::Reused;
            }
        }
        TreemapScanDecision::ScanRequired
    }

    /// Adopt a finished walk of `path`.
    ///
    /// A walk of a directory the canvas no longer shows is never painted: the breadcrumb the user
    /// reads must match the data under it.
    pub fn adopt_listing(&mut self, path: &Path, listing: TreemapListing) -> bool {
        if path != self.current_path.as_path() {
            return false;
        }
        self.show_listing(listing);
        true
    }

    /// Adopt the immediate listing of `path` before its directory sizes are measured.
    ///
    /// This is the same one-level listing a finished walk produces, with directories still
    /// `Pending`. It is painted at once so navigation and inspection never wait for the whole
    /// subtree, and it is not retained by the cache: the finished measurement replaces it.
    pub fn adopt_progress_listing(&mut self, path: &Path, listing: TreemapListing) -> bool {
        if path != self.current_path.as_path() {
            return false;
        }
        self.show_listing(listing);
        true
    }

    /// Apply the rows a measurement published for `path`.
    ///
    /// Rows are matched by their exact path, never by position, because the listing is re-ranked as
    /// sizes land. The selection is deliberately kept: it names an entry path, and that entry only
    /// moves. Updates for a directory the canvas no longer shows are dropped.
    pub fn apply_measurements(&mut self, path: &Path, updates: &[EntryMeasurement]) -> bool {
        if path != self.current_path.as_path() {
            return false;
        }
        self.items.apply_measurements(updates)
    }

    /// Re-rank the listing after a batch of measurements. Sorting once per batch keeps a walk of a
    /// wide directory from re-sorting the canvas after every row.
    pub fn sort_listing(&mut self) {
        self.items.sort_for_display();
    }

    /// Settle the canvas after the walk that was measuring it ended in an error.
    ///
    /// Pending rows become unavailable, so the header stops calling the total a subtotal and no
    /// row keeps saying it is still being measured after the walk has stopped. The listing is
    /// marked failed either way, so a canvas that had nothing left pending still reports a partial
    /// total instead of painting the disproved rows as the folder's exact size.
    pub fn settle_failure(&mut self) {
        self.items.settle_failure();
    }

    /// Drop what the canvas shows after an operation or a restore completed.
    ///
    /// The cache drops its own copy, but the canvas also holds the shown listing in its own
    /// `Arc`, so it has to drop that separately: leaving it on screen would paint pre-operation
    /// data under a breadcrumb that no longer describes it. The hovered item and the selection
    /// belonged to that listing and go with it.
    ///
    /// A canvas that had a listing on screen, or a walk in flight, is marked for a walk the next
    /// time it is shown, so returning to the tab does not end at an empty canvas. A canvas that
    /// was never used is left alone: first entering the tab must not walk the disk because some
    /// other tab changed something.
    pub fn invalidate(&mut self) {
        let in_use = self.has_scanned || self.is_scanning;
        self.items = TreemapListing::default();
        self.hovered_item = None;
        self.pinned_item = None;
        self.has_scanned = false;
        self.pending_refresh |= in_use;
    }

    /// The directory to walk again when the canvas is next shown, if an invalidation happened
    /// while it was off screen.
    ///
    /// Taking the request clears it, so a caller that asks on every frame starts one walk rather
    /// than one per frame. A canvas that is already walking keeps the request: the walk in flight
    /// decides the listing, and the request survives if that walk turns out to predate the
    /// operation.
    /// Apply verified whole-entry removals directly to the canvas listing.
    ///
    /// Returns `true` if the canvas stays trustworthy (either updated in place or unaffected),
    /// or `false` if the canvas had to be invalidated and must walk the disk again.
    pub fn apply_removed_entries(
        &mut self,
        removed: &[RemovedEntryRecord],
        trash_dir: Option<&Path>,
        resolved_bytes: &HashMap<PathBuf, Option<u64>>,
    ) -> bool {
        if !self.has_scanned && !self.is_scanning {
            return true;
        }
        if self.is_scanning || !self.items.complete || self.items.walk_failed {
            self.invalidate();
            return false;
        }
        let mut updated = false;
        for record in removed {
            let bytes = resolved_bytes.get(&record.path).copied().flatten();
            match self
                .items
                .apply_removed_entry(&self.current_path, record, bytes, trash_dir)
            {
                TreemapPatchOutcome::Evict => {
                    self.invalidate();
                    return false;
                }
                TreemapPatchOutcome::Updated => updated = true,
                TreemapPatchOutcome::Unaffected => {}
            }
        }
        if updated {
            self.hovered_item = None;
            self.pinned_item = None;
        }
        true
    }

    pub fn take_entry_refresh(&mut self) -> Option<PathBuf> {
        if !self.pending_refresh {
            return None;
        }
        self.pending_refresh = false;
        Some(self.current_path.clone())
    }

    fn show_listing(&mut self, listing: TreemapListing) {
        self.items = listing;
        self.has_scanned = true;
        self.hovered_item = None;
        self.pinned_item = None;
        self.pending_refresh = false;
    }

    /// Address `path` and keep the breadcrumbs as the prefix that leads to it.
    fn focus(&mut self, path: PathBuf) {
        if self.current_path != path {
            self.items = TreemapListing::default();
            self.has_scanned = false;
        }
        self.hovered_item = None;
        self.pinned_item = None;
        match self.breadcrumbs.iter().position(|crumb| *crumb == path) {
            Some(index) => self.breadcrumbs.truncate(index + 1),
            None => self.breadcrumbs.push(path.clone()),
        }
        self.current_path = path;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreemapAction {
    None,
    /// Show a directory the session may already have walked, without scanning it again.
    Navigate(PathBuf),
    /// Walk the directory again even when the session has a listing for it.
    TriggerScan(PathBuf),
    RevealInFinder(PathBuf),
    StageTrash(PathBuf),
}

/// True when some entries cannot be drawn: a zero-byte entry has no proportional area, and a
/// directory wider than the rectangle budget keeps only its aggregate on the canvas.
fn needs_fallback_list(items: &[DirectoryEntry]) -> bool {
    items.len() > TREEMAP_MAX_RECTANGLES || items.iter().any(|item| item.bytes == 0)
}

/// Space the card under the canvas owns: the tallest shape it takes — a pinned entry, whose name,
/// details, path and action row are each on their own line — plus the gap above it. A card that
/// claims more than this leaves the compact fallback list below it without room to draw.
const TREEMAP_CARD_RESERVE: f32 = 126.0;

/// The most a tile label paints: a name line and a size line, both inside the tile's own
/// rectangle.
const TILE_LABEL_FONT_SIZE: f32 = 10.0;
/// Space between a tile's left edge and its label, on both sides.
const TILE_LABEL_SIDE_INSET: f32 = 6.0;
/// Space above a tile's label, and the least that must stay free below it.
const TILE_LABEL_TOP_INSET: f32 = 5.0;
const TILE_LABEL_BOTTOM_INSET: f32 = 2.0;
/// The smallest tile that paints a label: narrower than this a name cannot be said at all, and
/// shorter than this not even one line fits.
const TILE_LABEL_MIN_WIDTH: f32 = 54.0;
const TILE_LABEL_MIN_HEIGHT: f32 = 16.0;

/// The size a folder's label carries.
///
/// The three unfinished states stay visibly distinct. A pending folder names the work still in
/// progress, a partial one shows the lower bound it has plus the marker that says so, and an
/// unavailable one never claims a number a walk did not produce.
fn folder_size_label(bytes: u64, state: MeasurementState, language: Language) -> String {
    match state {
        MeasurementState::Complete => human_bytes(bytes),
        MeasurementState::Pending => translate("Measuring…", language).to_string(),
        MeasurementState::Partial if bytes == 0 => translate("Not measured", language).to_string(),
        MeasurementState::Partial => format!(
            "{} · {}",
            human_bytes(bytes),
            translate("Partial total", language)
        ),
        MeasurementState::Unavailable => translate("Not measured", language).to_string(),
    }
}

/// The line a tile paints under an entry's name.
///
/// A tile is a few dozen points wide, so the unmeasured marker here is the single short word the
/// catalogue gives it rather than the sentence the hover card has room for. Both lines are fitted
/// to the tile before they are painted, so the shorter marker is a legibility choice, not the
/// safety net that keeps the label inside the rectangle — that is the distinction between the two
/// variants below.
enum TileSizeLine {
    /// A complete measurement, whose number is the whole size of the entry.
    Measured(String),
    /// An incomplete measurement, whose marker must never be separated from its number.
    Partial(String),
}

impl TileSizeLine {
    /// The text this line may paint in a tile `max_width` points wide, if it may paint at all.
    ///
    /// A complete measurement is shortened like every other label. The number of an incomplete
    /// measurement is only painted when its marker fits beside it: a shortened `500.0 Med…` would
    /// report part of a walk as if it were the folder's whole size, so the line is dropped instead.
    fn fitted(&self, max_width: f32, measure: impl Fn(&str) -> Vec2) -> Option<String> {
        match self {
            Self::Measured(text) => Some(fitted_text(text, max_width, measure)),
            Self::Partial(text) => {
                if measure(text).x <= max_width {
                    Some(text.clone())
                } else {
                    None
                }
            }
        }
    }
}

fn tile_size_line(bytes: u64, state: MeasurementState, language: Language) -> TileSizeLine {
    match state {
        MeasurementState::Complete => TileSizeLine::Measured(human_bytes(bytes)),
        MeasurementState::Pending => {
            TileSizeLine::Partial(translate("Measuring…", language).to_string())
        }
        MeasurementState::Partial if bytes == 0 => {
            TileSizeLine::Partial(translate("Not measured", language).to_string())
        }
        MeasurementState::Partial => TileSizeLine::Partial(format!(
            "{} · {}",
            human_bytes(bytes),
            translate("Partial", language)
        )),
        MeasurementState::Unavailable => {
            TileSizeLine::Partial(translate("Not measured", language).to_string())
        }
    }
}

/// Shorten `text` with an ellipsis until `measure` reports it fits `max_width`.
///
/// The ellipsis is part of the measured text, so the fitted string — not the original one — is what
/// fits. Width grows with every character kept, so the longest fitting prefix is found by halves
/// instead of one measurement per character.
fn fitted_text(text: &str, max_width: f32, measure: impl Fn(&str) -> Vec2) -> String {
    if measure(text).x <= max_width {
        return text.to_owned();
    }
    let characters = text.chars().collect::<Vec<_>>();
    let mut fits = 0usize;
    let mut too_wide = characters.len();
    while fits < too_wide {
        let middle = (fits + too_wide).div_ceil(2);
        let mut candidate: String = characters[..middle].iter().collect();
        candidate.push('…');
        if measure(&candidate).x <= max_width {
            fits = middle;
        } else {
            too_wide = middle - 1;
        }
    }
    if fits == 0 {
        // Not even one character plus the ellipsis fits: the tile is too narrow to say anything.
        return String::new();
    }
    let mut fitted: String = characters[..fits].iter().collect();
    fitted.push('…');
    fitted
}

/// Paint an entry's name and size inside the entry's own rectangle.
///
/// A tile can be a few dozen points wide while a file name — and a localized size — is far wider,
/// so both lines are fitted to the tile instead of being painted over the neighbouring one. The
/// size line is dropped when the tile is too short for two lines or when an incomplete measurement
/// cannot fit its marker beside its number, and the full name and size stay available in the card
/// below the canvas.
fn paint_tile_label(
    painter: &egui::Painter,
    rect: Rect,
    name: &str,
    size: &TileSizeLine,
    text_color: Color32,
) {
    let max_width = rect.width() - TILE_LABEL_SIDE_INSET * 2.0;
    let max_height = rect.height() - TILE_LABEL_TOP_INSET - TILE_LABEL_BOTTOM_INSET;
    if max_width <= 0.0 || max_height <= 0.0 {
        return;
    }
    let font = egui::FontId::proportional(TILE_LABEL_FONT_SIZE);
    let measure = |text: &str| {
        painter
            .layout_no_wrap(text.to_owned(), font.clone(), text_color)
            .size()
    };
    let fitted_name = fitted_text(name, max_width, measure);
    let position = rect.min + Vec2::new(TILE_LABEL_SIDE_INSET, TILE_LABEL_TOP_INSET);
    if let Some(fitted_size) = size.fitted(max_width, measure) {
        let galley = painter.layout_no_wrap(
            format!("{fitted_name}\n{fitted_size}"),
            font.clone(),
            text_color,
        );
        if galley.size().y <= max_height {
            painter.galley(position, galley, text_color);
            return;
        }
    }
    let galley = painter.layout_no_wrap(fitted_name, font, Color32::WHITE);
    if galley.size().y <= max_height {
        painter.galley(position, galley, text_color);
    }
}

/// Entries the layout did not draw, in the listing's own measured-first order.
///
/// These stay reachable through the compact secondary list instead of being assigned an arbitrary
/// byte weight just to earn a rectangle. A `TreemapListing` keeps its rows ranked for display, so
/// this only filters them: a repaint never re-sorts the fallback, and a measured row never sits
/// below an unfinished one with a larger subtotal.
pub fn undrawn_entries<'a>(
    items: &'a [DirectoryEntry],
    drawn: &HashSet<PathBuf>,
) -> Vec<&'a DirectoryEntry> {
    items
        .iter()
        .filter(|item| !drawn.contains(&item.path))
        .collect()
}

/// Linear interpolation between two colours, channel by channel.
fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

impl TreemapCategory {
    /// Monochrome tile shade: one hue, separated by depth so neighbouring tiles stay distinct
    /// without introducing a second accent colour. Light appearance uses grey tiles with dark
    /// labels; dark appearance lifts the same shades just above the background.
    fn shade(self, theme: &ThemeMode) -> Color32 {
        let level = match self {
            Self::Folder => 1.0,
            Self::Code => 0.88,
            Self::Media => 0.78,
            Self::Document => 0.68,
            Self::Archive => 0.58,
            Self::Other => 0.48,
            Self::System => 0.38,
        };
        let target = if theme.is_dark() {
            Color32::from_rgb(0x3C, 0x3C, 0x3C)
        } else {
            Color32::from_rgb(0xBD, 0xBD, 0xB8)
        };
        lerp_color(theme.selected_surface(), target, 1.0 - level)
    }
}

pub fn render_treemap_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut TreemapViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> TreemapAction {
    let mut action = TreemapAction::None;
    let t = |key| translate(key, language);

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(t("Storage Treemap"))
                    .size(27.0)
                    .color(theme.text_primary()),
            );
            ui.label(
                RichText::new(t("Open a folder to inspect what occupies it."))
                    .size(11.5)
                    .color(theme.text_secondary()),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
            if primary_button(ui, theme, t("Scan Current"), true).clicked() {
                action = TreemapAction::TriggerScan(state.current_path.clone());
            }
            ui.add_space(6.0);
            if quiet_button(ui, theme, t("Scan Home"), true).clicked() {
                let home = macmaid_core::safety::dirs_home().unwrap_or_else(|| PathBuf::from("."));
                action = TreemapAction::TriggerScan(home);
            }
        });
    });
    ui.add_space(16.0);

    let total: u64 = state.items.iter().map(|item| item.bytes).sum();
    let status = if state.items.is_measuring() {
        format!(" · {}", t("Subtotal"))
    } else if state.items.is_partial() {
        format!(" · {}", t("Partial total"))
    } else {
        String::new()
    };
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            trailing_label(
                ui,
                RichText::new(format!(
                    "{} {} · {}{}",
                    state.items.len(),
                    item_label(state.items.len(), language),
                    human_bytes(total),
                    status
                ))
                .color(theme.text_secondary())
                .size(10.5),
            );
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let mut navigate_to = None;
                for (index, path) in state.breadcrumbs.iter().enumerate() {
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| "/".into());
                    let last = index + 1 == state.breadcrumbs.len();
                    if last {
                        ui.label(
                            RichText::new(name)
                                .size(11.5)
                                .strong()
                                .color(theme.text_primary()),
                        );
                    } else if ui
                        .add(egui::Link::new(
                            RichText::new(name).size(11.5).color(theme.text_secondary()),
                        ))
                        .clicked()
                    {
                        navigate_to = Some(index);
                    }
                    if !last {
                        ui.label(RichText::new("›").size(11.5).color(theme.text_secondary()));
                    }
                }
                if let Some(index) = navigate_to {
                    if let Some(target) = state.breadcrumbs.get(index).cloned() {
                        action = TreemapAction::Navigate(target);
                    }
                }
            });
        });
    });
    ui.add_space(2.0);
    ui.add(
        egui::Label::new(
            RichText::new(t(
                "Folder sizes include their subfolders. Each listing counts shared hard links once, so tiles are shares of this folder and are not a guarantee of reclaimable space.",
            ))
            .size(10.0)
            .color(theme.text_secondary()),
        )
        .wrap(),
    );

    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);

    // A zero-byte entry has no proportional area and the tail of a very wide directory is drawn as
    // one aggregate rectangle. Reserve a strip for the compact list that keeps those entries
    // reachable, so neither has to be given an invented byte weight to earn a rectangle.
    let fallback_reserve = if needs_fallback_list(&state.items) {
        160.0
    } else {
        0.0
    };
    let available = ui.available_size() - Vec2::new(0.0, TREEMAP_CARD_RESERVE + fallback_reserve);
    let canvas_size = Vec2::new(available.x.max(1.0), available.y.max(1.0));
    let (response, painter) = ui.allocate_painter(canvas_size, Sense::click_and_drag());
    let bounds = response.rect;
    painter.rect_filled(bounds, CornerRadius::same(9), theme.card_bg());

    let mut undrawn: Vec<&DirectoryEntry> = Vec::new();
    if state.items.is_empty() {
        painter.text(
            bounds.center(),
            egui::Align2::CENTER_CENTER,
            if state.is_scanning {
                t("Scanning...")
            } else if state.has_scanned {
                t("No storage data yet.")
            } else {
                t("Visualize disk space with a responsive, squarified treemap.")
            },
            egui::FontId::proportional(13.5),
            theme.text_secondary(),
        );
    } else {
        let padding = 4.0;
        let rects = compute_treemap_layout(
            &state.items,
            bounds.min.x + padding,
            bounds.min.y + padding,
            (bounds.width() - padding * 2.0).max(10.0),
            (bounds.height() - padding * 2.0).max(10.0),
        );
        let pointer = response.hover_pos();
        let clicked = response.clicked();
        let mut hovered = None;
        let mut clicked_tile = None;
        let mut drilldown = None;
        let mut drawn_paths = HashSet::new();

        for item in rects {
            if !item.is_aggregate {
                drawn_paths.insert(item.path.clone());
            }
            let rect = Rect::from_min_size(Pos2::new(item.x, item.y), Vec2::new(item.w, item.h));
            let is_hovered = pointer.is_some_and(|position| rect.contains(position));
            let is_pinned = state
                .pinned_item
                .as_ref()
                .is_some_and(|pinned| pinned.path == item.path);
            if is_hovered {
                hovered = Some(item.clone());
                if clicked {
                    clicked_tile = Some(item.clone());
                }
                if response.double_clicked() && item.is_dir && !item.is_aggregate {
                    // Navigation interrupts the measurement; it never waits for it.
                    drilldown = Some(item.path.clone());
                }
            }
            let base = item.category.shade(theme);
            let base = if is_hovered || is_pinned {
                base.gamma_multiply(1.12)
            } else {
                base
            };
            painter.rect(
                rect.shrink(1.0),
                CornerRadius::same(3),
                base,
                if is_pinned {
                    Stroke::new(2.5_f32, Color32::WHITE)
                } else if is_hovered {
                    Stroke::new(1.5_f32, Color32::WHITE)
                } else {
                    Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(0, 0, 0, 35))
                },
                egui::StrokeKind::Inside,
            );
            if item.w >= TILE_LABEL_MIN_WIDTH && item.h >= TILE_LABEL_MIN_HEIGHT {
                let size = tile_size_line(item.bytes, item.state, language);
                paint_tile_label(&painter, rect, &item.name, &size, theme.text_primary());
            }
        }
        state.hovered_item = hovered;
        if clicked {
            // A click is the only way to select, so the action card acts on what the user picked
            // deliberately rather than on whatever the pointer happens to cross on its way to the
            // buttons. Clicking the empty canvas clears the selection, and an aggregate rectangle
            // is not a real entry, so it never becomes one.
            state.pinned_item = clicked_tile.filter(|item| !item.is_aggregate);
        }
        undrawn = undrawn_entries(&state.items, &drawn_paths);

        if !undrawn.is_empty() && drawn_paths.is_empty() {
            painter.text(
                bounds.center(),
                egui::Align2::CENTER_CENTER,
                t("No file sizes to draw yet. Open a folder from the list below."),
                egui::FontId::proportional(13.0),
                theme.text_secondary(),
            );
        }

        if let Some(target) = drilldown {
            action = TreemapAction::Navigate(target);
        }
    }

    ui.add_space(8.0);
    card_frame(theme, 9).show(ui, |ui| {
        // The card follows the deliberate selection, so its actions survive the pointer leaving the
        // canvas. With nothing selected it previews the hovered entry read-only: a hover ends as
        // soon as the pointer moves towards the buttons, so it can never target one.
        let pinned = state.pinned_item.as_ref();
        if let Some(item) = pinned.or(state.hovered_item.as_ref()) {
            let selection = pinned.is_some_and(|selection| selection.path == item.path);
            let full_path = item.path.to_string_lossy().to_string();
            // One truncated label per line. A name or a path of this card's width is normally wider
            // than the center column, and a label that paints its whole text instead of shortening
            // it pushes everything beside it — the buttons included — out of the card. The full
            // path stays one hover away.
            ui.add(egui::Label::new(RichText::new(&item.name).strong()).truncate())
                .on_hover_text(&full_path);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(folder_size_label(item.bytes, item.state, language))
                        .color(theme.accent())
                        .strong(),
                );
                ui.label(
                    RichText::new(format!("{:.1}%", item.percentage)).color(theme.text_secondary()),
                );
            });
            ui.add(
                egui::Label::new(
                    RichText::new(&full_path)
                        .size(10.5)
                        .color(theme.text_secondary()),
                )
                .truncate(),
            )
            .on_hover_text(&full_path);
            if selection {
                // The actions get a row of their own, so the card's text can never take the width
                // they need, and the row wraps instead of clipping a button at the narrowest
                // window the app allows.
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    // `open` takes an argument string, so a path that is not valid UTF-8 cannot be
                    // passed to it exactly. The action is disabled rather than run on a lossy path.
                    match item.path.to_str() {
                        Some(_) => {
                            if ui.button(t("Reveal in Finder")).clicked() {
                                action = TreemapAction::RevealInFinder(item.path.clone());
                            }
                        }
                        None => {
                            ui.add_enabled(false, egui::Button::new(t("Reveal in Finder")));
                        }
                    }
                    if ui
                        .button(RichText::new(t("Move to Trash")).color(theme.danger()))
                        .clicked()
                    {
                        action = TreemapAction::StageTrash(item.path.clone());
                    }
                });
            }
        } else {
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    t("Hover over an item to inspect it."),
                    t("Double-click a folder to open it.")
                ))
                .color(theme.text_secondary())
                .size(11.0),
            );
        }
    });

    if !undrawn.is_empty() {
        ui.add_space(8.0);
        card_frame(theme, 9).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Also in this folder")).strong().size(11.0));
                ui.label(
                    RichText::new(t("Entries without a drawn rectangle are listed here."))
                        .size(10.0)
                        .color(theme.text_secondary()),
                );
            });
            ui.add_space(4.0);
            let row_height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .id_salt("treemap_undrawn")
                .max_height(96.0)
                .show_rows(ui, row_height, undrawn.len(), |ui, row_range| {
                    for index in row_range {
                        let item = undrawn[index];
                        let size = folder_size_label(item.bytes, item.state, language);
                        ui.horizontal(|ui| {
                            ui.set_min_height(row_height);
                            if item.is_dir {
                                if ui
                                    .add(egui::Link::new(
                                        RichText::new(format!("{}/", item.name)).size(11.0),
                                    ))
                                    .clicked()
                                {
                                    action = TreemapAction::Navigate(item.path.clone());
                                }
                            } else {
                                ui.label(RichText::new(item.name.clone()).size(11.0));
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    trailing_label(
                                        ui,
                                        RichText::new(size)
                                            .size(10.5)
                                            .color(theme.text_secondary()),
                                    );
                                },
                            );
                        });
                    }
                });
        });
    }

    action
}
