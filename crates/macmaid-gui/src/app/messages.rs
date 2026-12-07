//! Bounded messages exchanged between background workers and the render thread.
//!
//! The queue is deliberately small and the render loop drains it in bounded batches, so a scanner
//! can never turn one frame into unbounded work. Message payloads carry the generation or epoch
//! the worker started in, which is what lets the controller reject stale results.

use std::path::PathBuf;
use std::time::Duration;

use crate::app_icons::BundleIconPixels;
use crate::treemap_cache::TreemapListing;
use macmaid_core::analyzer::EntryMeasurement;
use macmaid_core::apps::{AppComponent, InstalledApplication};
use macmaid_core::browser_storage::BrowserProfileReport;
use macmaid_core::doctor::DiagnosticCheck;
use macmaid_core::memory::ProcessInfo;
use macmaid_core::models::ScanResult;
use macmaid_core::operations::OperationReport;
use macmaid_core::purge::ProjectArtifact;
use macmaid_core::smart_downloads::SmartDownloadsReport;
use macmaid_core::snapshots::SnapshotInfo;
use macmaid_core::system::DiskStats;
use macmaid_core::update::UpdateStatus;

use super::{DeveloperScan, HistoryResult};

/// Bounded queue between workers and the render thread.
///
/// A worker blocks briefly when the UI is behind instead of growing an unbounded backlog. The
/// render loop drains at most [`MAX_WORKER_MESSAGES_PER_FRAME`] messages per tick, so a burst that
/// arrives between frames can never turn one frame into unbounded work.
pub(super) const WORKER_QUEUE_CAPACITY: usize = 256;
pub(super) const MAX_WORKER_MESSAGES_PER_FRAME: usize = 64;

/// Measurement rows one Storage Treemap publication may carry before it is sent.
pub(super) const TREEMAP_MEASUREMENT_BATCH_ROWS: usize = 32;
/// The longest a single measured row waits for the next publication.
pub(super) const TREEMAP_MEASUREMENT_FLUSH_INTERVAL: Duration = Duration::from_millis(100);

pub(super) enum WorkerMessage {
    CleanScanned(u64, Result<ScanResult, String>),
    AppsScanned(u64, Result<Vec<InstalledApplication>, String>),
    AppIconsLoaded(u64, Vec<(String, Option<BundleIconPixels>)>),
    AppComponentsLoaded(u64, String, Vec<AppComponent>),
    DiskStatsLoaded(Option<DiskStats>),
    PurgeScanned(u64, Result<Vec<ProjectArtifact>, String>),
    DeveloperScanned(u64, Result<DeveloperScan, String>),
    MemorySampled(Result<Vec<ProcessInfo>, String>),
    MemoryIconLoaded {
        bundle_path: String,
        pixels: Option<BundleIconPixels>,
    },
    MemoryIconsLoaded(Vec<(String, Option<BundleIconPixels>)>),
    TreemapUpdated {
        generation: u64,
        /// The exact path this walk started in, so its result can never be painted under another
        /// breadcrumb.
        path: PathBuf,
        /// The cache epoch the walk started in. A walk from an older epoch predates a completed
        /// operation and is not retained.
        epoch: u64,
        update: TreemapUpdate,
    },
    DuplicatesScanned(
        u64,
        Result<Vec<macmaid_core::duplicates::DuplicateGroup>, String>,
    ),
    LargeFilesScanned(
        u64,
        Result<Vec<macmaid_core::large_files::LargeOldFile>, String>,
    ),
    DownloadsScanned(u64, Result<SmartDownloadsReport, String>),
    BrowserScanned(u64, Result<Vec<BrowserProfileReport>, String>),
    DoctorScanned(Result<(Vec<DiagnosticCheck>, Vec<SnapshotInfo>), String>),
    UpdateChecked(Result<UpdateStatus, String>),
    HistoryLoaded(HistoryResult),
    OperationFinished(Result<OperationReport, String>),
}

/// What one Storage Treemap worker reports, in the order it happens.
pub(super) enum TreemapUpdate {
    /// The anchored immediate listing, published before any descendant is measured.
    Listed(TreemapListing),
    /// Rows whose size changed since the previous publication, matched by exact path.
    Measured(Vec<EntryMeasurement>),
    /// The finished measurement, or the error that stopped the walk.
    Finished(Result<TreemapListing, String>),
}
