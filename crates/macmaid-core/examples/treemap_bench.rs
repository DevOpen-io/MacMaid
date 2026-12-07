//! Repeatable timing for the Storage Treemap walk.
//!
//! The fixture is built once in a disposable directory with a known shape, then the immediate
//! listing, the measurement walk and the full analyzer run are timed over the same tree. Run it
//! with `cargo run --release -p macmaid-core --example treemap_bench`; pass a directory count and
//! a files-per-directory count to change the shape.
//!
//! This is a manual measurement tool, not a test: it prints numbers and never asserts a wall-clock
//! budget, because a shared machine cannot promise one.

use std::fs;
use std::path::Path;
use std::time::Instant;

use macmaid_core::analyzer::IncrementalAnalyzer;

fn build_fixture(root: &Path, directories: usize, files_per_directory: usize) {
    for directory in 0..directories {
        let dir = root.join(format!("group-{directory:03}"));
        fs::create_dir_all(&dir).expect("fixture directory");
        for file in 0..files_per_directory {
            let path = dir.join(format!("file-{file:03}.dat"));
            fs::write(&path, [0u8; 4096]).expect("fixture file");
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let directories = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(200);
    let files_per_directory = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(50);

    let fixture = tempfile::Builder::new()
        .prefix("macmaid-treemap-bench")
        .tempdir()
        .expect("fixture");
    // /var is a symlink to /private/var on macOS and the walk refuses a symlinked ancestor, so the
    // measured root is the resolved one.
    let root = fs::canonicalize(fixture.path()).expect("canonical fixture");
    let started = Instant::now();
    build_fixture(&root, directories, files_per_directory);
    eprintln!(
        "fixture: {} directories x {} files = {} entries built in {:.2?}",
        directories,
        files_per_directory,
        directories * files_per_directory,
        started.elapsed()
    );

    let started = Instant::now();
    let listing = IncrementalAnalyzer::list_immediate(&root, None).expect("listing");
    let list_elapsed = started.elapsed();
    eprintln!(
        "list_immediate: {:?} ({} entries)",
        list_elapsed,
        listing.entries.len()
    );

    let started = Instant::now();
    let measured =
        IncrementalAnalyzer::measure_sizes(&listing, None, |_, _| {}, |_| {}).expect("measurement");
    let measure_elapsed = started.elapsed();
    eprintln!(
        "measure_sizes: {:?} ({} bytes)",
        measure_elapsed,
        measured
            .entries
            .iter()
            .map(|entry| entry.bytes)
            .sum::<u64>()
    );

    let started = Instant::now();
    let report = IncrementalAnalyzer::analyze(&root, 20, 0, None, |_, _, _| {}).expect("analyze");
    let analyze_elapsed = started.elapsed();
    eprintln!(
        "analyze: {:?} ({} bytes, {} items)",
        analyze_elapsed, report.total_bytes, report.total_items
    );
}
