//! Repeatable read-only scan measurements over a disposable fixture.
//!
//! Every scan targets either the fixture passed on the command line or the fake HOME in the
//! environment. Nothing is staged, deleted or sent to a manager. The one exception is the
//! application inventory, which reads `/Applications` and the system metadata read-only because
//! its search roots are fixed; its line is labelled `host` and is not comparable across machines.
//!
//! ```sh
//! scripts/bench/fixtures.sh build/bench/home-10k 10000
//! HOME=$PWD/build/bench/home-10k/home \
//!   cargo run --release -p macmaid-core --example scan_bench -- \
//!   $PWD/build/bench/home-10k/home ${BENCH_REPS:-5}
//! ```
//!
//! Each result is one line: metric, repetitions, minimum, median, maximum, p95 and a result count
//! so a fast but empty scan cannot look like a win.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use macmaid_core::analyzer::IncrementalAnalyzer;
use macmaid_core::apps::ApplicationManager;
use macmaid_core::cancellation::CancellationToken;
use macmaid_core::config::Config;
use macmaid_core::developer::DeveloperStorageCenter;
use macmaid_core::duplicates::DuplicateFinder;
use macmaid_core::large_files::LargeOldFileScanner;
use macmaid_core::models::CleanupProfile;
use macmaid_core::purge::ProjectPurgeManager;
use macmaid_core::scanner::Scanner;

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index]
}

fn report(name: &str, mut samples: Vec<Duration>, count: usize) {
    samples.sort();
    let millis: Vec<f64> = samples
        .iter()
        .map(|sample| sample.as_secs_f64() * 1_000.0)
        .collect();
    let median = percentile(&millis, 0.5);
    let p95 = percentile(&millis, 0.95);
    println!(
        "METRIC {name} n={} min_ms={:.3} median_ms={:.3} max_ms={:.3} p95_ms={:.3} results={count}",
        millis.len(),
        millis.first().copied().unwrap_or(f64::NAN),
        median,
        millis.last().copied().unwrap_or(f64::NAN),
        p95
    );
}

fn measure<T>(name: &str, reps: usize, mut run: impl FnMut() -> (T, usize)) {
    let mut samples = Vec::with_capacity(reps);
    let mut count = 0;
    for _ in 0..reps {
        let started = Instant::now();
        let (value, items) = run();
        samples.push(started.elapsed());
        count = items;
        drop(value);
    }
    report(name, samples, count);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let home = PathBuf::from(args.next().expect("fixture home path"));
    let reps: usize = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(5);
    assert!(home.is_dir(), "fixture home must exist: {}", home.display());
    println!(
        "ENV home={} reps={reps} os={} arch={}",
        home.display(),
        std::env::consts::OS,
        std::env::consts::ARCH
    );

    let config = Config::default();
    assert_eq!(
        config.config_dir.parent().and_then(|path| path.parent()),
        Some(home.as_path()),
        "HOME must point at the fixture; refusing to scan a different home"
    );
    let scanner = Scanner::new(config);

    for (name, profile) in [
        ("smart_clean_safe", CleanupProfile::Safe),
        ("smart_clean_developer", CleanupProfile::Developer),
    ] {
        measure(name, reps, || {
            let report = scanner.scan(profile, false, false, None, |_, _, _| {});
            (report.items.len(), report.items.len())
        });
    }

    measure("project_purge", reps, || {
        let artifacts =
            ProjectPurgeManager::scan_projects(std::slice::from_ref(&home), None, |_, _, _| {});
        (artifacts.len(), artifacts.len())
    });

    measure("duplicates", reps, || {
        let groups =
            DuplicateFinder::find_duplicates(std::slice::from_ref(&home), 1024, None, |_, _, _| {});
        (groups.len(), groups.len())
    });

    measure("large_files", reps, || {
        let files = LargeOldFileScanner::scan(
            std::slice::from_ref(&home),
            1024 * 1024,
            Some(30),
            None,
            |_, _| {},
        );
        (files.len(), files.len())
    });

    let treemap = home.join("Documents/treemap");
    measure("treemap_list", reps, || {
        let listing = IncrementalAnalyzer::list_immediate(&treemap, None).expect("listing");
        (listing.entries.len(), listing.entries.len())
    });
    measure("treemap_measure", reps, || {
        let listing = IncrementalAnalyzer::list_immediate(&treemap, None).expect("listing");
        let measured = IncrementalAnalyzer::measure_sizes(&listing, None, |_, _| {}, |_| {})
            .expect("measurement");
        (measured.entries.len(), measured.entries.len())
    });
    measure("analyzer_report", reps, || {
        let report =
            IncrementalAnalyzer::analyze(&treemap, 20, 0, None, |_, _, _| {}).expect("analyzer");
        (report.total_items, report.total_items)
    });

    measure("developer_storage", reps, || {
        let sections = DeveloperStorageCenter::scan_storage(None);
        (sections.len(), sections.len())
    });

    // Fixed search roots make this read-only host inventory, not a fixture measurement.
    measure("app_inventory_host", reps.min(3), || {
        let apps = ApplicationManager::scan_applications(None);
        (apps.len(), apps.len())
    });

    // Cancellation latency: cancel while the scan is walking the fixture and require the scan to
    // report `cancelled` instead of a partial success. Staging a token here is authorization only
    // for this read-only call.
    let mut cancelled = Vec::with_capacity(reps);
    let mut cancelled_status = 0;
    for _ in 0..reps {
        let token = CancellationToken::new();
        let trigger = token.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            trigger.cancel();
        });
        let started = Instant::now();
        let report = scanner.scan(
            CleanupProfile::Developer,
            false,
            false,
            Some(&token),
            |_, _, _| {},
        );
        cancelled.push(started.elapsed());
        if report.status == "cancelled" {
            cancelled_status += 1;
        }
        canceller.join().expect("canceller");
    }
    report("smart_clean_cancel", cancelled, cancelled_status);

    let mut cancelled = Vec::with_capacity(reps);
    let mut cancelled_status = 0;
    for _ in 0..reps {
        let token = CancellationToken::new();
        let trigger = token.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            trigger.cancel();
        });
        let started = Instant::now();
        let groups = DuplicateFinder::find_duplicates(
            std::slice::from_ref(&home),
            1024,
            Some(&token),
            |_, _, _| {},
        );
        cancelled.push(started.elapsed());
        if groups.is_empty() {
            cancelled_status += 1;
        }
        canceller.join().expect("canceller");
    }
    report("duplicates_cancel", cancelled, cancelled_status);

    // Peak RSS of this measurement process, so a scan result that silently allocates the fixture
    // into memory is visible next to the timings.
    if let Ok(usage) = rusage_maxrss_kb() {
        println!("METRIC process_max_rss_kb value={usage}");
    }
    println!("DONE");
}

#[cfg(target_os = "macos")]
fn rusage_maxrss_kb() -> Result<u64, String> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: getrusage writes one rusage into the provided pointer, which is valid for that.
    let status = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
    if status != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: the call succeeded and initialized the structure.
    let usage = unsafe { usage.assume_init() };
    Ok(usage.ru_maxrss as u64 / 1024)
}

#[cfg(not(target_os = "macos"))]
fn rusage_maxrss_kb() -> Result<u64, String> {
    Err("rusage is only collected on macOS".into())
}
