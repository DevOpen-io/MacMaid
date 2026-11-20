//! Live scan progress shared by every scanning desktop view.
//!
//! A scan runs off the render thread, so a view that only knows "a scan is running" looks frozen
//! while a walk visits hundreds of thousands of paths. This module owns the per-tab lifecycle of
//! the compact indicator: which scan is current, what it reports, and the single slot through
//! which a scanner hands its newest report to the render thread. It holds no plans, paths or
//! tokens and cannot start or stop a scan.

use crate::views::sidebar::NavTab;
use macmaid_core::duplicates::DuplicatePhase;
use macmaid_core::purge::PurgePhase;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// How often a scanner callback may hand an update to the GUI thread. A walk can visit thousands
/// of paths per second while the indicator only needs a few updates per second.
pub const PROGRESS_MIN_INTERVAL: Duration = Duration::from_millis(150);

/// Longest path fragment kept in an update. The label is truncated for display anyway; the bound
/// keeps a deep path from being copied through the channel and into the hover tooltip repeatedly.
const MAX_PATH_CHARS: usize = 240;

/// Longest stage text kept in an update.
const MAX_STAGE_CHARS: usize = 96;

static HOME_PREFIX: LazyLock<Option<String>> =
    LazyLock::new(|| std::env::var("HOME").ok().filter(|home| !home.is_empty()));

/// A tab that runs its own scan. Updates are keyed by scope so one tab can never paint another
/// tab's progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScanScope {
    SmartClean,
    AppUninstaller,
    ProjectPurge,
    DeveloperStorage,
    Treemap,
    Duplicates,
    LargeFiles,
    Downloads,
    BrowserPrivacy,
}

impl ScanScope {
    pub const ALL: [Self; 9] = [
        Self::SmartClean,
        Self::AppUninstaller,
        Self::ProjectPurge,
        Self::DeveloperStorage,
        Self::Treemap,
        Self::Duplicates,
        Self::LargeFiles,
        Self::Downloads,
        Self::BrowserPrivacy,
    ];

    pub fn tab(self) -> NavTab {
        match self {
            Self::SmartClean => NavTab::SmartClean,
            Self::AppUninstaller => NavTab::AppUninstaller,
            Self::ProjectPurge => NavTab::ProjectPurge,
            Self::DeveloperStorage => NavTab::DeveloperStorage,
            Self::Treemap => NavTab::StorageTreemap,
            Self::Duplicates => NavTab::DuplicateFinder,
            Self::LargeFiles => NavTab::LargeFiles,
            Self::Downloads => NavTab::SmartDownloads,
            Self::BrowserPrivacy => NavTab::BrowserPrivacy,
        }
    }

    /// The scope whose indicator belongs on `tab`, if the tab scans at all.
    pub fn for_tab(tab: NavTab) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.tab() == tab)
    }

    /// Stage shown from the moment the scan starts, before the worker reports anything. It names
    /// the work instead of claiming a percentage the scanner cannot know.
    pub fn initial_stage(self) -> &'static str {
        match self {
            Self::SmartClean => "Scanning...",
            Self::AppUninstaller => "Scanning installed applications...",
            Self::ProjectPurge => "Scanning project build artifacts...",
            Self::DeveloperStorage => "Scanning developer caches...",
            Self::Treemap => "Scanning storage...",
            Self::Duplicates => "Scanning duplicate files...",
            Self::LargeFiles => "Scanning large files...",
            Self::Downloads => "Scanning Downloads...",
            Self::BrowserPrivacy => "Scanning browser storage...",
        }
    }

    /// Catalog key for the counted unit of this scanner, or `""` when it reports no count. Each
    /// scanner counts its own unit; the unit is never reused across scopes.
    pub fn processed_unit(self) -> &'static str {
        match self {
            Self::ProjectPurge => "folders",
            Self::Treemap | Self::Duplicates | Self::LargeFiles => "entries",
            Self::SmartClean
            | Self::AppUninstaller
            | Self::DeveloperStorage
            | Self::Downloads
            | Self::BrowserPrivacy => "",
        }
    }
}

/// One progress report as it travels from a scanner to the indicator. Strings are bounded here,
/// on the worker side, so the render frame never owns an unbounded path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanProgress {
    pub stage: String,
    pub path: Option<String>,
    pub processed: Option<u64>,
}

impl ScanProgress {
    pub fn new(stage: &str, path: Option<&str>, processed: Option<u64>) -> Self {
        Self {
            stage: head_bounded(stage, MAX_STAGE_CHARS),
            path: path.and_then(display_path),
            processed,
        }
    }
}

/// The scan a tab is currently running.
#[derive(Clone, Debug)]
pub struct ActiveScan {
    pub scope: ScanScope,
    pub generation: u64,
    pub progress: ScanProgress,
}

impl ActiveScan {
    pub fn processed_unit(&self) -> &'static str {
        self.scope.processed_unit()
    }
}

/// One running scan's newest progress report.
///
/// A walk can report far more often than the visible strip repaints, so reports are not queued:
/// each one replaces the report that was waiting. The slot therefore holds at most one bounded
/// `ScanProgress` no matter how long the scan runs or how far behind the render thread is.
#[derive(Debug, Default)]
struct ScanProgressSlot {
    latest: Mutex<Option<ScanProgress>>,
}

impl ScanProgressSlot {
    fn publish(&self, progress: ScanProgress) {
        let mut latest = self
            .latest
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *latest = Some(progress);
    }

    fn take(&self) -> Option<ScanProgress> {
        self.latest
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

/// The worker end of one scan's progress slot. The handle is generation-bound by construction: a
/// newer scan of the same scope receives a new slot, so a report from a superseded worker can
/// only fill the slot nobody reads and cannot repaint or clear the newer strip.
#[derive(Clone, Debug)]
pub struct ScanProgressHandle {
    generation: u64,
    slot: Arc<ScanProgressSlot>,
}

impl ScanProgressHandle {
    /// The generation the completion message must carry back to the registry.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Replace the scan's latest report. An older report still waiting in the slot is dropped
    /// instead of being delivered after this one.
    pub fn report(&self, progress: ScanProgress) {
        self.slot.publish(progress);
    }
}

struct ActiveScanState {
    scan: ActiveScan,
    slot: Arc<ScanProgressSlot>,
}

/// Per-tab scan lifecycle. A single monotonic counter hands out generations, so a result from a
/// scan that a newer one superseded is dropped instead of overwriting the newer state, and an
/// indicator only exists while its own scan is running.
#[derive(Default)]
pub struct ScanProgressRegistry {
    active: HashMap<ScanScope, ActiveScanState>,
    next_generation: u64,
}

impl ScanProgressRegistry {
    /// Start the indicator for `scope` immediately, before the worker produces its first report,
    /// and hand the worker the only endpoint that can fill this scan's progress slot.
    pub fn begin(&mut self, scope: ScanScope) -> ScanProgressHandle {
        self.next_generation += 1;
        let generation = self.next_generation;
        let slot = Arc::new(ScanProgressSlot::default());
        self.active.insert(
            scope,
            ActiveScanState {
                scan: ActiveScan {
                    scope,
                    generation,
                    progress: ScanProgress::new(scope.initial_stage(), None, None),
                },
                slot: Arc::clone(&slot),
            },
        );
        ScanProgressHandle { generation, slot }
    }

    /// Move the newest worker report of `scope` into its indicator. The render loop calls this on
    /// the visible tab's tick, so a worker never wakes the GUI and never waits behind it.
    /// Returns `false` when no scan is running or nothing new was reported.
    pub fn take(&mut self, scope: ScanScope) -> bool {
        let Some(state) = self.active.get_mut(&scope) else {
            return false;
        };
        let Some(progress) = state.slot.take() else {
            return false;
        };
        state.scan.progress = progress;
        true
    }

    /// Move the visible tab's newest report into its indicator, if that tab is scanning.
    pub fn take_visible(&mut self, tab: NavTab) -> bool {
        ScanScope::for_tab(tab).is_some_and(|scope| self.take(scope))
    }

    /// Clear the indicator of one scan. Returns `false` when it was already superseded or done.
    pub fn finish(&mut self, scope: ScanScope, generation: u64) -> bool {
        if self
            .active
            .get(&scope)
            .is_some_and(|state| state.scan.generation == generation)
        {
            self.active.remove(&scope);
            true
        } else {
            false
        }
    }

    pub fn active(&self, scope: ScanScope) -> Option<&ActiveScan> {
        self.active.get(&scope).map(|state| &state.scan)
    }

    pub fn active_for_tab(&self, tab: NavTab) -> Option<&ActiveScan> {
        ScanScope::for_tab(tab).and_then(|scope| self.active(scope))
    }
}

/// Worker-side sampler that keeps a scanner callback from replacing the progress slot more often
/// than `min_interval`.
///
/// A report whose stage differs from the last one delivered is a phase change — the next scan
/// step, or the start of one artifact measurement — and always passes. Dropping it would leave
/// the strip describing work that already ended, because the next stage can be hundreds of walked
/// folders away. A report that repeats the current stage is an ordinary walk or hashing sample
/// and is coalesced to at most one per interval, so a scanner that reports every entry cannot
/// allocate and publish for every entry. Nothing is allocated while a sample is throttled.
#[derive(Debug)]
pub struct ProgressThrottle {
    min_interval: Duration,
    last: Option<Instant>,
    stage: Option<String>,
}

impl ProgressThrottle {
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            last: None,
            stage: None,
        }
    }

    pub fn accept(
        &mut self,
        stage: &str,
        path: Option<&str>,
        processed: Option<u64>,
    ) -> Option<ScanProgress> {
        let now = Instant::now();
        let phase_change = self.stage.as_deref() != Some(stage);
        if !phase_change {
            if let Some(last) = self.last {
                if now.saturating_duration_since(last) < self.min_interval {
                    return None;
                }
            }
        }
        self.last = Some(now);
        if phase_change {
            self.stage = Some(stage.to_string());
        }
        Some(ScanProgress::new(stage, path, processed))
    }
}

/// Stage text for one Project Purge report. `Measuring` and the `Discovering` report that follows
/// it are distinct stages, so the newest report always shows the walk that resumed instead of a
/// measurement that already finished.
pub fn purge_stage(phase: PurgePhase) -> &'static str {
    match phase {
        PurgePhase::Discovering => "Finding project folders",
        PurgePhase::Measuring => "Measuring project artifacts",
    }
}

/// Stage text for one duplicate scan report. Entering `PrefixHashing` or `Hashing` is a phase
/// change, so the strip names the file being read instead of the last directory the walk happened
/// to visit.
pub fn duplicate_stage(phase: DuplicatePhase) -> &'static str {
    match phase {
        DuplicatePhase::Enumerating => "Scanning duplicate files...",
        DuplicatePhase::PrefixHashing => "Reading duplicate candidates...",
        DuplicatePhase::Hashing => "Hashing duplicate candidates...",
    }
}

/// Counted unit for one duplicate scan report. The walk count says nothing about hashing, so both
/// hashing phases report no count instead of presenting the walk's total as their own.
pub fn duplicate_processed(phase: DuplicatePhase, processed: usize) -> Option<u64> {
    match phase {
        DuplicatePhase::Enumerating => Some(processed as u64),
        DuplicatePhase::PrefixHashing | DuplicatePhase::Hashing => None,
    }
}

/// A path shown in the indicator: home collapsed to `~`, control characters neutralised so a
/// file name cannot break the single-line label, and the identifying tail kept when it is long.
fn display_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let sanitized: String = trimmed
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let collapsed = match HOME_PREFIX.as_deref() {
        Some(home) => match sanitized.strip_prefix(home) {
            Some("") => "~".to_string(),
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => sanitized,
        },
        None => sanitized,
    };
    Some(tail_bounded(collapsed, MAX_PATH_CHARS))
}

fn head_bounded(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut bounded: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    bounded.push('…');
    bounded
}

fn tail_bounded(text: String, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text;
    }
    let mut bounded = String::with_capacity(max_chars);
    bounded.push('…');
    bounded.extend(text.chars().skip(count - max_chars + 1));
    bounded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(name: &str) -> ScanProgress {
        ScanProgress::new(name, None, None)
    }

    #[test]
    fn every_scope_maps_to_its_own_tab_and_back() {
        for scope in ScanScope::ALL {
            assert_eq!(ScanScope::for_tab(scope.tab()), Some(scope));
            assert!(!scope.initial_stage().is_empty());
        }
        assert_eq!(ScanScope::for_tab(NavTab::Settings), None);
    }

    #[test]
    fn indicator_lives_only_for_the_running_scan() {
        let mut registry = ScanProgressRegistry::default();
        assert!(registry.active(ScanScope::Duplicates).is_none());

        let scan = registry.begin(ScanScope::Duplicates);
        let generation = scan.generation();
        assert_eq!(
            registry.active(ScanScope::Duplicates).map(|a| a.generation),
            Some(generation),
            "the indicator must exist before the worker reports anything"
        );

        scan.report(stage("Finding files"));
        assert!(registry.take(ScanScope::Duplicates));
        assert_eq!(
            registry
                .active(ScanScope::Duplicates)
                .map(|active| active.progress.stage.as_str()),
            Some("Finding files")
        );

        assert!(registry.finish(ScanScope::Duplicates, generation));
        assert!(
            registry.active(ScanScope::Duplicates).is_none(),
            "the indicator must disappear once its scan finished"
        );
        assert!(!registry.finish(ScanScope::Duplicates, generation));
    }

    #[test]
    fn a_superseded_scan_cannot_repaint_or_clear_its_replacement() {
        let mut registry = ScanProgressRegistry::default();
        let stale = registry.begin(ScanScope::LargeFiles);
        let current = registry.begin(ScanScope::LargeFiles);
        let current_generation = current.generation();

        stale.report(stage("Old path"));
        assert!(
            !registry.take(ScanScope::LargeFiles),
            "a superseded scan writes to its own orphaned slot, never the newer strip"
        );
        assert!(
            !registry.finish(ScanScope::LargeFiles, stale.generation()),
            "a stale result must not clear the newer indicator"
        );
        assert_eq!(
            registry.active(ScanScope::LargeFiles).map(|a| a.generation),
            Some(current_generation)
        );
    }

    #[test]
    fn progress_never_crosses_between_tabs() {
        let mut registry = ScanProgressRegistry::default();
        let purge = registry.begin(ScanScope::ProjectPurge);
        let treemap = registry.begin(ScanScope::Treemap);

        treemap.report(stage("Scanning storage..."));
        assert!(registry.take(ScanScope::Treemap));
        assert!(
            !registry.take(ScanScope::Duplicates),
            "a report must not paint a tab that is not scanning"
        );
        assert!(
            !registry.finish(ScanScope::ProjectPurge, treemap.generation()),
            "another tab's generation must be rejected"
        );
        assert_eq!(
            registry
                .active(ScanScope::ProjectPurge)
                .map(|active| active.progress.stage.clone()),
            Some(ScanScope::ProjectPurge.initial_stage().to_string())
        );
        assert!(registry.finish(ScanScope::ProjectPurge, purge.generation()));
        assert!(registry.active(ScanScope::Treemap).is_some());
    }

    #[test]
    fn a_burst_of_reports_keeps_only_the_newest_state() {
        let mut registry = ScanProgressRegistry::default();
        let scan = registry.begin(ScanScope::LargeFiles);

        for processed in 0..50_000u64 {
            scan.report(ScanProgress::new(
                ScanScope::LargeFiles.initial_stage(),
                Some("/tmp/burst"),
                Some(processed),
            ));
        }

        assert!(registry.take(ScanScope::LargeFiles));
        assert_eq!(
            registry
                .active(ScanScope::LargeFiles)
                .and_then(|active| active.progress.processed),
            Some(49_999),
            "the slot keeps the newest state instead of queueing every report"
        );
        assert!(
            !registry.take(ScanScope::LargeFiles),
            "taking the slot drains it until the worker publishes again"
        );
    }

    #[test]
    fn a_report_after_completion_cannot_resurrect_the_indicator() {
        let mut registry = ScanProgressRegistry::default();
        let scan = registry.begin(ScanScope::Treemap);
        scan.report(stage("Scanning storage..."));
        assert!(registry.finish(ScanScope::Treemap, scan.generation()));

        scan.report(stage("Late report"));
        assert!(!registry.take(ScanScope::Treemap));
        assert!(registry.active(ScanScope::Treemap).is_none());
    }

    #[test]
    fn processed_units_are_owned_by_the_scanning_scope() {
        assert_eq!(ScanScope::ProjectPurge.processed_unit(), "folders");
        assert_eq!(ScanScope::Duplicates.processed_unit(), "entries");
        assert_eq!(ScanScope::Treemap.processed_unit(), "entries");
        for scope in [ScanScope::SmartClean, ScanScope::AppUninstaller] {
            assert_eq!(scope.processed_unit(), "");
        }
    }

    #[test]
    fn long_paths_keep_the_identifying_tail_and_stay_bounded() {
        let long = format!("/{}/dist/bundle.js", "segment".repeat(200));
        let update = ScanProgress::new("Scanning storage...", Some(&long), Some(7));
        let path = update.path.expect("a path is kept");
        assert!(
            path.chars().count() <= MAX_PATH_CHARS,
            "a long path must stay bounded, got {} chars",
            path.chars().count()
        );
        assert!(path.starts_with('…'));
        assert!(path.ends_with("dist/bundle.js"));
    }

    #[test]
    fn home_prefix_is_collapsed_and_control_characters_are_neutralised() {
        let home = std::env::var("HOME").expect("tests run with HOME set");
        let path = format!("{home}/Library/Caches/bad\nname");
        let update = ScanProgress::new("Scanning User Caches", Some(&path), None);
        let shown = update.path.expect("a path is kept");
        assert_eq!(shown, "~/Library/Caches/bad name");
    }

    #[test]
    fn empty_paths_are_dropped_instead_of_rendering_a_blank_row() {
        assert_eq!(
            ScanProgress::new("Scanning...", Some("   "), None).path,
            None
        );
        assert_eq!(ScanProgress::new("Scanning...", None, None).path, None);
    }

    #[test]
    fn throttle_passes_the_first_update_and_then_waits() {
        let mut throttled = ProgressThrottle::new(Duration::from_secs(3600));
        assert!(throttled.accept("Scanning...", Some("/a"), None).is_some());
        assert!(
            throttled.accept("Scanning...", Some("/b"), None).is_none(),
            "a callback inside the interval must not wake the GUI thread"
        );

        let mut unthrottled = ProgressThrottle::new(Duration::ZERO);
        assert!(unthrottled
            .accept("Scanning...", Some("/a"), None)
            .is_some());
        assert!(unthrottled
            .accept("Scanning...", Some("/b"), None)
            .is_some());
    }

    #[test]
    fn a_phase_change_is_delivered_inside_the_sampling_interval() {
        // An hour of interval stands for any interval: the phase must not be the thing that waits.
        let mut throttle = ProgressThrottle::new(Duration::from_secs(3600));
        assert!(throttle
            .accept(purge_stage(PurgePhase::Discovering), Some("~/a"), Some(200))
            .is_some());
        assert!(
            throttle
                .accept(purge_stage(PurgePhase::Discovering), Some("~/b"), Some(400))
                .is_none(),
            "a sample of the same stage stays coalesced"
        );
        assert!(
            throttle
                .accept(
                    purge_stage(PurgePhase::Measuring),
                    Some("~/b/target"),
                    Some(400)
                )
                .is_some(),
            "a measurement start must reach the strip even inside the interval"
        );
        assert!(
            throttle
                .accept(
                    purge_stage(PurgePhase::Discovering),
                    Some("~/b/target"),
                    Some(400)
                )
                .is_some(),
            "the walk that resumes after a measurement must reach the strip"
        );
    }

    #[test]
    fn back_to_back_measurements_and_the_walk_between_them_are_all_delivered() {
        let mut throttle = ProgressThrottle::new(PROGRESS_MIN_INTERVAL);
        let sequence = [
            (purge_stage(PurgePhase::Discovering), "~/one/target", 200u64),
            (purge_stage(PurgePhase::Measuring), "~/one/target", 200),
            (purge_stage(PurgePhase::Discovering), "~/one/target", 200),
            (
                purge_stage(PurgePhase::Measuring),
                "~/two/node_modules",
                201,
            ),
            (
                purge_stage(PurgePhase::Discovering),
                "~/two/node_modules",
                201,
            ),
        ];
        let delivered: Vec<String> = sequence
            .into_iter()
            .filter_map(|(stage, path, scanned)| throttle.accept(stage, Some(path), Some(scanned)))
            .map(|update| update.path.unwrap_or_default())
            .collect();
        assert_eq!(
            delivered,
            vec![
                "~/one/target",
                "~/one/target",
                "~/one/target",
                "~/two/node_modules",
                "~/two/node_modules"
            ],
            "two measurements back to back and the walk after them must all be shown"
        );
    }

    #[test]
    fn every_smart_clean_stage_reaches_the_strip() {
        // Smart Clean reports only stage boundaries, so no stage may be coalesced into another.
        let mut throttle = ProgressThrottle::new(PROGRESS_MIN_INTERVAL);
        let stages = [
            "Scanning User Caches",
            "Scanning Logs & Diagnostics",
            "Scanning Saved Application State",
            "Scanning Browser Caches",
            "Scanning Installer Files",
            "Scanning Developer Tools",
            "Scanning Trash",
            "Scanning Temporary Files",
            "Scan Complete",
        ];
        for stage in stages {
            assert!(
                throttle.accept(stage, None, None).is_some(),
                "the stage {stage:?} was dropped by the sampling gate"
            );
        }
    }

    #[test]
    fn repeated_duplicate_hashing_reports_are_coalesced() {
        let mut throttle = ProgressThrottle::new(Duration::from_secs(3600));
        assert!(throttle
            .accept(
                duplicate_stage(DuplicatePhase::Enumerating),
                Some("~/a"),
                Some(500)
            )
            .is_some());
        assert!(
            throttle
                .accept(
                    duplicate_stage(DuplicatePhase::PrefixHashing),
                    Some("~/candidate.bin"),
                    None
                )
                .is_some(),
            "the prefix phase must be reported before the first potentially slow read"
        );
        assert!(
            throttle
                .accept(
                    duplicate_stage(DuplicatePhase::PrefixHashing),
                    Some("~/other-candidate.bin"),
                    None
                )
                .is_none(),
            "the next prefix read of the same phase is a sample and may be coalesced"
        );
        assert!(
            throttle
                .accept(
                    duplicate_stage(DuplicatePhase::Hashing),
                    Some("~/big.bin"),
                    None
                )
                .is_some(),
            "the full-hash phase must be reported before the first slow hash"
        );
        assert!(
            throttle
                .accept(
                    duplicate_stage(DuplicatePhase::Hashing),
                    Some("~/other.bin"),
                    None
                )
                .is_none(),
            "the next file of the same phase is a sample and must not flood the GUI thread"
        );
    }

    #[test]
    fn duplicate_hashing_progress_never_reuses_the_walk_count() {
        assert_eq!(
            duplicate_processed(DuplicatePhase::Enumerating, 1_500),
            Some(1_500),
            "the walk reports the entries it visited"
        );
        assert_eq!(
            duplicate_processed(DuplicatePhase::PrefixHashing, 3),
            None,
            "prefix reads are not walk entries, so the count is omitted"
        );
        assert_eq!(
            duplicate_processed(DuplicatePhase::Hashing, 3),
            None,
            "hashed files are not walk entries, so the count is omitted"
        );
    }

    #[test]
    fn progress_stage_labels_stay_localized_and_distinct() {
        for phase in [PurgePhase::Discovering, PurgePhase::Measuring] {
            assert_ne!(purge_stage(phase), "");
        }
        assert_ne!(
            purge_stage(PurgePhase::Discovering),
            purge_stage(PurgePhase::Measuring)
        );
        assert_ne!(
            duplicate_stage(DuplicatePhase::PrefixHashing),
            duplicate_stage(DuplicatePhase::Hashing)
        );
        assert_ne!(
            duplicate_stage(DuplicatePhase::Enumerating),
            duplicate_stage(DuplicatePhase::PrefixHashing)
        );
        assert_eq!(
            duplicate_stage(DuplicatePhase::Enumerating),
            ScanScope::Duplicates.initial_stage(),
            "the walk keeps the stage the indicator starts with"
        );
    }
}
