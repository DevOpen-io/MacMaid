//! Public behaviour of the read-only container runtime inventory.
//!
//! Every test passes an explicit fixture home to `ContainerRuntimeInventory::detect`, so no test
//! reads or replaces the process `HOME`. Host interactions go through a recording probe; the one
//! test of the real probe uses a fake `docker` script and a socket in a private temp directory.

use macmaid_core::cancellation::CancellationToken;
use macmaid_core::container_runtimes::{
    parse_docker_system_df, ContainerRuntime, ContainerRuntimeInventory, DockerQuery,
    DockerResourceKind, DockerUsage, RuntimeKind, RuntimeProbe, RuntimeState, SystemProbe,
};
use macmaid_core::system::{size_of, CommandResult};
use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

const DF_JSONL: &str = r#"{"Active":"2","Reclaimable":"1.2GB (50%)","Size":"2.4GB","TotalCount":"5","Type":"Images"}
{"Active":"1","Reclaimable":"0B","Size":"12.5MB","TotalCount":"1","Type":"Containers"}
{"Active":"0","Reclaimable":"300MB (100%)","Size":"300MB","TotalCount":"2","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"1.5GB","Size":"1.5GB","TotalCount":"40","Type":"Build Cache"}"#;

#[derive(Default)]
struct FakeProbe {
    open_sockets: HashSet<PathBuf>,
    alive_pids: HashSet<i32>,
    /// `None` means no Docker CLI is installed.
    df: Option<CommandResult>,
    df_calls: RefCell<Vec<PathBuf>>,
}

impl FakeProbe {
    fn with_socket(socket: PathBuf, df: Option<CommandResult>) -> Self {
        Self {
            open_sockets: HashSet::from([socket]),
            df,
            ..Self::default()
        }
    }
}

impl RuntimeProbe for FakeProbe {
    fn socket_accepts(&self, socket: &Path) -> bool {
        self.open_sockets.contains(socket)
    }

    fn process_alive(&self, pid: i32) -> bool {
        self.alive_pids.contains(&pid)
    }

    fn docker_system_df(
        &self,
        socket: &Path,
        _cancellation: Option<&CancellationToken>,
    ) -> DockerQuery {
        self.df_calls.borrow_mut().push(socket.to_path_buf());
        match &self.df {
            Some(result) => DockerQuery::Completed(result.clone()),
            None => DockerQuery::CliMissing,
        }
    }
}

fn ok(stdout: &str) -> Option<CommandResult> {
    Some(CommandResult {
        status: 0,
        stdout: stdout.into(),
        stderr: String::new(),
    })
}

fn fixture_home() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("mm-rt-")
        .tempdir()
        .expect("temp home");
    let home = fs::canonicalize(dir.path()).expect("canonical home");
    (dir, home)
}

fn write(path: &Path, len: usize) {
    fs::create_dir_all(path.parent().expect("parent")).expect("parent dir");
    fs::write(path, vec![0xA5u8; len]).expect("fixture file");
}

/// A Colima profile directory and its Lima instance and data disk.
fn colima_profile(home: &Path, profile: &str, instance: &str, disk_len: usize) {
    write(&home.join(".colima").join(profile).join("colima.yaml"), 512);
    write(
        &home.join(".colima/_lima").join(instance).join("disk"),
        disk_len,
    );
    write(
        &home
            .join(".colima/_lima/_disks")
            .join(instance)
            .join("datadisk"),
        disk_len * 2,
    );
}

fn detect(home: &Path, probe: &FakeProbe) -> Vec<ContainerRuntime> {
    ContainerRuntimeInventory::detect(home, probe, None).expect("inventory")
}

fn sum_sizes(paths: &[PathBuf]) -> u64 {
    paths.iter().map(|path| size_of(path, None)).sum()
}

#[test]
fn a_home_without_runtimes_reports_nothing() {
    let (_dir, home) = fixture_home();
    write(&home.join("Documents/notes.txt"), 64);
    assert!(detect(&home, &FakeProbe::default()).is_empty());
}

#[test]
fn a_stopped_colima_profile_reports_disk_only_and_never_queries_docker() {
    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 64 * 1024);
    // A stale socket file from a previous run does not make the runtime running.
    write(&home.join(".colima/default/docker.sock"), 0);

    let probe = FakeProbe {
        df: ok(DF_JSONL),
        ..FakeProbe::default()
    };
    let runtimes = detect(&home, &probe);

    assert_eq!(runtimes.len(), 1, "{runtimes:?}");
    let colima = &runtimes[0];
    assert_eq!(colima.kind, RuntimeKind::Colima);
    assert_eq!(colima.profile.as_deref(), Some("default"));
    assert_eq!(colima.state, RuntimeState::Stopped);
    assert_eq!(colima.docker_usage, DockerUsage::NotRunning);
    assert_eq!(
        colima.docker_socket.as_deref(),
        Some(home.join(".colima/default/docker.sock").as_path())
    );
    assert_eq!(
        colima.data_paths,
        vec![
            home.join(".colima/default"),
            home.join(".colima/_lima/colima"),
            home.join(".colima/_lima/_disks/colima"),
        ]
    );
    assert!(colima.disk_bytes >= 3 * 64 * 1024, "{}", colima.disk_bytes);
    assert_eq!(colima.disk_bytes, sum_sizes(&colima.data_paths));
    assert!(
        probe.df_calls.borrow().is_empty(),
        "a stopped runtime must never be asked for docker usage"
    );
}

#[test]
fn every_colima_profile_is_reported_with_its_own_disk() {
    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 16 * 1024);
    colima_profile(&home, "work", "colima-work", 96 * 1024);
    // An instance whose profile directory is gone still occupies disk and must be reported.
    write(&home.join(".colima/_lima/colima-old/disk"), 32 * 1024);
    // Shared Lima folders are not a profile.
    write(&home.join(".colima/_lima/_config/override.yaml"), 128);
    // A directory without colima.yaml is not a profile.
    fs::create_dir_all(home.join(".colima/notaprofile")).expect("dir");

    let runtimes = detect(&home, &FakeProbe::default());
    let profiles: Vec<_> = runtimes
        .iter()
        .map(|runtime| runtime.profile.clone().unwrap_or_default())
        .collect();
    assert_eq!(profiles, vec!["default", "old", "work"]);

    let work = &runtimes[2];
    assert_eq!(
        work.data_paths,
        vec![
            home.join(".colima/work"),
            home.join(".colima/_lima/colima-work"),
            home.join(".colima/_lima/_disks/colima-work"),
        ]
    );
    assert_eq!(work.disk_bytes, sum_sizes(&work.data_paths));
    assert!(work.disk_bytes > runtimes[0].disk_bytes);
    assert_eq!(
        runtimes[2].docker_socket.as_deref(),
        Some(home.join(".colima/work/docker.sock").as_path())
    );
}

#[test]
fn a_file_shared_between_profiles_is_counted_once() {
    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 64 * 1024);
    colima_profile(&home, "work", "colima-work", 16 * 1024);
    fs::hard_link(
        home.join(".colima/_lima/_disks/colima/datadisk"),
        home.join(".colima/_lima/colima-work/shared-datadisk"),
    )
    .expect("hard link");

    let runtimes = detect(&home, &FakeProbe::default());
    let total: u64 = runtimes.iter().map(|runtime| runtime.disk_bytes).sum();
    assert_eq!(
        total,
        size_of(&home.join(".colima"), None),
        "the per-profile sum must equal the real allocation of ~/.colima"
    );
}

#[test]
fn symlinks_are_never_followed() {
    let (_dir, home) = fixture_home();
    let (_outside_dir, outside) = fixture_home();
    write(&outside.join("huge.img"), 512 * 1024);

    colima_profile(&home, "default", "colima", 8 * 1024);
    symlink(
        outside.join("huge.img"),
        home.join(".colima/_lima/colima/linked.img"),
    )
    .expect("file symlink");
    // A symlinked ~/.orbstack is not OrbStack data on this disk.
    symlink(&outside, home.join(".orbstack")).expect("dir symlink");

    let runtimes = detect(&home, &FakeProbe::default());
    assert_eq!(runtimes.len(), 1, "{runtimes:?}");
    assert!(
        runtimes[0].disk_bytes < 512 * 1024,
        "the symlinked image must not be counted: {}",
        runtimes[0].disk_bytes
    );

    // With real OrbStack data present, the symlinked ~/.orbstack is still not measured.
    write(
        &home.join("Library/Group Containers/HUAQ24HBR6.dev.orbstack/data/data.img"),
        4096,
    );
    let orbstack = detect(&home, &FakeProbe::default())
        .into_iter()
        .find(|runtime| runtime.kind == RuntimeKind::OrbStack)
        .expect("orbstack detected from its group container");
    assert_eq!(
        orbstack.data_paths,
        vec![home.join("Library/Group Containers/HUAQ24HBR6.dev.orbstack/data")]
    );
    assert!(orbstack.disk_bytes < 512 * 1024);
}

#[test]
fn docker_desktop_orbstack_and_lima_are_detected_from_their_data() {
    let (_dir, home) = fixture_home();
    write(
        &home.join("Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw"),
        8192,
    );
    write(
        &home.join("Library/Group Containers/HUAQ24HBR6.dev.orbstack/data/data.img"),
        8192,
    );
    write(&home.join(".orbstack/config/docker.json"), 64);
    write(&home.join(".lima/dev/lima.yaml"), 256);
    write(&home.join(".lima/dev/disk"), 8192);
    write(&home.join(".lima/_disks/extra/datadisk"), 4096);
    symlink(
        home.join(".lima/dev"),
        home.join(".lima/_disks/extra/in_use_by"),
    )
    .expect("link");
    // A Lima directory without lima.yaml is not an instance.
    fs::create_dir_all(home.join(".lima/scratch")).expect("dir");

    let runtimes = detect(&home, &FakeProbe::default());
    let kinds: Vec<_> = runtimes.iter().map(|runtime| runtime.kind).collect();
    assert_eq!(
        kinds,
        vec![
            RuntimeKind::DockerDesktop,
            RuntimeKind::OrbStack,
            RuntimeKind::Lima
        ]
    );

    let docker = &runtimes[0];
    assert_eq!(
        docker.docker_socket.as_deref(),
        Some(home.join(".docker/run/docker.sock").as_path())
    );
    let orbstack = &runtimes[1];
    assert_eq!(orbstack.data_paths.len(), 2);
    assert_eq!(
        orbstack.docker_socket.as_deref(),
        Some(home.join(".orbstack/run/docker.sock").as_path())
    );
    let lima = &runtimes[2];
    assert_eq!(lima.profile.as_deref(), Some("dev"));
    assert_eq!(
        lima.data_paths,
        vec![home.join(".lima/dev"), home.join(".lima/_disks/extra")]
    );
    assert_eq!(
        lima.docker_socket.as_deref(),
        Some(home.join(".lima/dev/sock/docker.sock").as_path())
    );
    for runtime in &runtimes {
        assert_eq!(runtime.state, RuntimeState::Stopped);
        assert_eq!(runtime.disk_bytes, sum_sizes(&runtime.data_paths));
    }
}

#[test]
fn a_running_runtime_reports_docker_usage_from_its_own_socket() {
    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 4096);
    colima_profile(&home, "work", "colima-work", 4096);
    let socket = home.join(".colima/work/docker.sock");
    let probe = FakeProbe::with_socket(socket.clone(), ok(DF_JSONL));

    let runtimes = detect(&home, &probe);
    assert_eq!(*probe.df_calls.borrow(), vec![socket]);

    assert_eq!(runtimes[0].state, RuntimeState::Stopped);
    assert_eq!(runtimes[0].docker_usage, DockerUsage::NotRunning);
    let work = &runtimes[1];
    assert_eq!(work.state, RuntimeState::Running);
    let DockerUsage::Available(rows) = &work.docker_usage else {
        panic!("expected docker usage, got {:?}", work.docker_usage);
    };
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].kind, DockerResourceKind::Images);
    assert_eq!(rows[0].size_bytes, 2_400_000_000);
    assert_eq!(rows[0].reclaimable_bytes, 1_200_000_000);
    assert_eq!(rows[0].total_count, Some(5));
    assert_eq!(rows[0].active, Some(2));
    assert_eq!(rows[3].kind, DockerResourceKind::BuildCache);
}

#[test]
fn a_running_runtime_without_a_docker_cli_is_a_normal_state() {
    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 4096);
    let probe = FakeProbe::with_socket(home.join(".colima/default/docker.sock"), None);

    let runtimes = detect(&home, &probe);
    assert_eq!(runtimes[0].state, RuntimeState::Running);
    assert_eq!(runtimes[0].docker_usage, DockerUsage::CliMissing);
    assert!(runtimes[0].disk_bytes > 0);
}

#[test]
fn failed_or_garbage_docker_output_is_unreadable_not_an_error() {
    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 4096);
    let socket = home.join(".colima/default/docker.sock");
    for result in [
        ok("this is not json"),
        ok(""),
        Some(CommandResult {
            status: 124,
            stdout: String::new(),
            stderr: "command timed out".into(),
        }),
        Some(CommandResult {
            status: 1,
            stdout: DF_JSONL.into(),
            stderr: "error".into(),
        }),
    ] {
        let probe = FakeProbe::with_socket(socket.clone(), result);
        let runtimes = detect(&home, &probe);
        assert_eq!(runtimes[0].state, RuntimeState::Running);
        assert_eq!(runtimes[0].docker_usage, DockerUsage::Unreadable);
    }
}

#[test]
fn a_lima_vm_running_without_docker_is_running_with_disk_only() {
    let (_dir, home) = fixture_home();
    write(&home.join(".lima/vm/lima.yaml"), 64);
    fs::write(home.join(".lima/vm/ha.pid"), "4242\n").expect("pid file");
    let probe = FakeProbe {
        alive_pids: HashSet::from([4242]),
        df: ok(DF_JSONL),
        ..FakeProbe::default()
    };

    let runtimes = detect(&home, &probe);
    assert_eq!(runtimes[0].state, RuntimeState::Running);
    assert_eq!(runtimes[0].docker_usage, DockerUsage::NotRunning);
    assert!(probe.df_calls.borrow().is_empty());

    // A pid file left by a dead host agent is not a running VM.
    let dead = FakeProbe::default();
    assert_eq!(detect(&home, &dead)[0].state, RuntimeState::Stopped);
}

#[test]
fn a_cancelled_inventory_fails_instead_of_returning_partial_results() {
    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 4096);
    let token = CancellationToken::new();
    token.cancel();
    assert!(ContainerRuntimeInventory::detect(&home, &FakeProbe::default(), Some(&token)).is_err());
}

#[test]
fn docker_system_df_json_lines_and_arrays_are_parsed() {
    let rows = parse_docker_system_df(DF_JSONL).expect("json lines");
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[2].kind, DockerResourceKind::LocalVolumes);
    assert_eq!(rows[2].size_bytes, 300_000_000);
    assert_eq!(rows[2].reclaimable_bytes, 300_000_000);

    let array = r#"[{"Type":"Images","TotalCount":3,"Active":1,"Size":1000,"Reclaimable":400},
                   {"Type":"Future Thing","Size":"1GB"}]"#;
    let rows = parse_docker_system_df(array).expect("array with numbers");
    assert_eq!(rows.len(), 1, "unknown types are skipped");
    assert_eq!(rows[0].size_bytes, 1000);
    assert_eq!(rows[0].reclaimable_bytes, 400);
    assert_eq!(rows[0].total_count, Some(3));
}

#[test]
fn empty_or_garbage_docker_output_is_rejected() {
    assert_eq!(parse_docker_system_df(""), None);
    assert_eq!(parse_docker_system_df("  \n "), None);
    assert_eq!(
        parse_docker_system_df("Cannot connect to the Docker daemon"),
        None
    );
    assert_eq!(parse_docker_system_df("[1, 2, 3]"), None);
    assert_eq!(parse_docker_system_df(r#"{"Type":"Images""#), None);
    assert_eq!(
        parse_docker_system_df(&format!("{DF_JSONL}\nnot json")),
        None,
        "one corrupt line makes the whole report unreadable"
    );
    assert_eq!(
        parse_docker_system_df(r#"{"Type":"Images","Size":"huge"}"#),
        None
    );
    // Reclaimable can never exceed the size it is part of.
    let rows =
        parse_docker_system_df(r#"{"Type":"Images","Size":"1MB","Reclaimable":"5MB"}"#).unwrap();
    assert_eq!(rows[0].reclaimable_bytes, 1_000_000);
}

#[test]
fn the_system_probe_targets_the_runtime_socket_explicitly() {
    use std::os::unix::fs::PermissionsExt;
    // Unix socket paths are limited to just under 104 bytes on macOS. sandbox-exec rejects writes
    // outside the disposable fixture, so the socket lives in the fixture's own TMPDIR and the
    // harness keeps that path short; the remaining files can use a longer directory inside it.
    let tmp = std::env::temp_dir();
    let socket = tmp.join(format!("s{}.sock", std::process::id()));
    let _listener = std::os::unix::net::UnixListener::bind(&socket)
        .unwrap_or_else(|error| panic!("bind {}: {error}", socket.display()));
    let dir = tempfile::Builder::new()
        .prefix("mmrt")
        .tempdir_in(&tmp)
        .expect("temp dir");
    let base = fs::canonicalize(dir.path()).expect("canonical");
    let args_file = base.join("args");
    let cli = base.join("docker");
    fs::write(
        &cli,
        format!(
            "#!/bin/sh\necho \"$@\" > '{}'\nprintf '%s\\n' '{}'\n",
            args_file.display(),
            r#"{"Type":"Images","TotalCount":"1","Active":"1","Size":"1kB","Reclaimable":"0B"}"#
        ),
    )
    .expect("fake cli");
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).expect("chmod");

    let probe = SystemProbe::with_docker_cli(Some(cli));
    assert!(probe.socket_accepts(&socket));
    assert!(!probe.socket_accepts(&base.join("missing.sock")));
    assert!(
        !probe.socket_accepts(&args_file),
        "a regular file is not a socket"
    );
    // A symlink that currently names the real socket is still refused: the endpoint a caller
    // validated must be the endpoint that is connected to, not whatever the link points at now.
    let alias = base.join("alias.sock");
    std::os::unix::fs::symlink(&socket, &alias).expect("socket symlink");
    assert!(
        !probe.socket_accepts(&alias),
        "a symlinked socket is never connected"
    );

    let DockerQuery::Completed(result) = probe.docker_system_df(&socket, None) else {
        panic!("the configured CLI must run");
    };
    assert!(result.succeeded(), "{result:?}");
    let args = fs::read_to_string(&args_file).expect("args recorded");
    assert_eq!(
        args.trim(),
        format!("--host unix://{} system df --format json", socket.display())
    );
    assert_eq!(
        parse_docker_system_df(&result.stdout).unwrap()[0].size_bytes,
        1000
    );

    let missing = SystemProbe::with_docker_cli(None);
    assert_eq!(
        missing.docker_system_df(&socket, None),
        DockerQuery::CliMissing
    );
    let _ = fs::remove_file(&socket);
}

#[test]
fn a_data_root_below_a_symlinked_ancestor_is_not_measured() {
    let (_dir, home) = fixture_home();
    let (_outside_dir, outside) = fixture_home();
    write(&home.join(".colima/default/colima.yaml"), 512);
    write(&outside.join("colima/disk"), 1 << 20);
    write(&outside.join("_disks/colima/datadisk"), 1 << 20);
    symlink(&outside, home.join(".colima/_lima")).expect("link");

    let runtimes = detect(&home, &FakeProbe::default());
    assert_eq!(runtimes.len(), 1);
    let colima = &runtimes[0];
    assert_eq!(colima.data_paths, vec![home.join(".colima/default")]);
    assert!(
        colima.disk_bytes < 1 << 20,
        "files reached through a symlinked ancestor were counted: {}",
        colima.disk_bytes
    );
}

#[test]
fn lima_disks_without_an_owner_stay_in_the_inventory() {
    let (_dir, home) = fixture_home();
    write(&home.join(".lima/dev/lima.yaml"), 256);
    write(&home.join(".lima/dev/disk"), 8192);
    // Lima removes `in_use_by` when the instance stops; the disk keeps its data.
    write(&home.join(".lima/_disks/extra/datadisk"), 1 << 20);

    let runtimes = detect(&home, &FakeProbe::default());
    assert_eq!(runtimes.len(), 2);
    let dev = &runtimes[0];
    assert_eq!(dev.profile.as_deref(), Some("dev"));
    assert_eq!(dev.data_paths, vec![home.join(".lima/dev")]);
    let unattached = &runtimes[1];
    assert_eq!(unattached.kind, RuntimeKind::Lima);
    assert_eq!(unattached.profile, None);
    assert_eq!(unattached.data_paths, vec![home.join(".lima/_disks/extra")]);
    assert_eq!(unattached.docker_socket, None);
    assert!(unattached.disk_bytes >= 1 << 20);
}

#[test]
fn a_sparse_disk_image_counts_only_its_allocated_blocks() {
    use std::os::unix::fs::MetadataExt;

    let (_dir, home) = fixture_home();
    let image = home.join("Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw");
    fs::create_dir_all(image.parent().expect("parent")).expect("dir");
    let logical = 64u64 << 30;
    fs::File::create(&image)
        .and_then(|file| file.set_len(logical))
        .expect("sparse image");
    let allocated = fs::metadata(&image).expect("meta").blocks() * 512;
    assert!(
        allocated < logical,
        "fixture file system did not create a sparse file"
    );

    let runtimes = detect(&home, &FakeProbe::default());
    assert_eq!(runtimes.len(), 1);
    assert_eq!(runtimes[0].disk_bytes, allocated);
    assert!(runtimes[0].disk_complete);
}

#[test]
fn an_unreadable_directory_marks_the_size_as_incomplete() {
    use std::os::unix::fs::PermissionsExt;

    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 4096);
    let locked = home.join(".colima/_lima/colima/locked");
    write(&locked.join("hidden"), 4096);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock");

    let runtimes = detect(&home, &FakeProbe::default());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("unlock");

    assert_eq!(runtimes.len(), 1);
    assert!(!runtimes[0].disk_complete);
    assert!(
        runtimes[0].disk_bytes > 0,
        "readable data is still reported"
    );

    let readable = detect(&home, &FakeProbe::default());
    assert!(readable[0].disk_complete);
}

#[test]
fn discovery_and_probes_never_go_through_a_symlinked_ancestor() {
    let (_dir, home) = fixture_home();
    let (_outside_dir, outside) = fixture_home();
    // A valid Colima profile whose private Lima home is a symlink to an unrelated folder.
    write(&home.join(".colima/default/colima.yaml"), 512);
    write(&outside.join("colima/ha.pid"), 0);
    fs::write(outside.join("colima/ha.pid"), "4242").expect("pid");
    fs::create_dir_all(outside.join("colima-ghost")).expect("ghost instance");
    // A real folder without `colima.yaml` is a profile only if the link is listed.
    fs::create_dir_all(home.join(".colima/ghost")).expect("ghost profile dir");
    symlink(&outside, home.join(".colima/_lima")).expect("lima link");
    // Docker Desktop data is real, but its socket directory is reached through a symlink.
    write(
        &home.join("Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw"),
        4096,
    );
    fs::create_dir_all(outside.join("docker/run")).expect("run dir");
    symlink(outside.join("docker"), home.join(".docker")).expect("docker link");

    let probe = FakeProbe {
        open_sockets: HashSet::from([home.join(".docker/run/docker.sock")]),
        alive_pids: HashSet::from([4242]),
        df: ok(DF_JSONL),
        ..FakeProbe::default()
    };
    let runtimes = detect(&home, &probe);

    let colima: Vec<_> = runtimes
        .iter()
        .filter(|runtime| runtime.kind == RuntimeKind::Colima)
        .collect();
    assert_eq!(
        colima.len(),
        1,
        "an instance listed through the link became a profile"
    );
    assert_eq!(colima[0].profile.as_deref(), Some("default"));
    assert_eq!(colima[0].data_paths, vec![home.join(".colima/default")]);
    assert_eq!(
        colima[0].state,
        RuntimeState::Stopped,
        "a pid file read through the link marked the runtime running"
    );

    let docker = runtimes
        .iter()
        .find(|runtime| runtime.kind == RuntimeKind::DockerDesktop)
        .expect("docker desktop");
    assert_eq!(docker.state, RuntimeState::Stopped);
    assert_eq!(docker.docker_socket, None);
    assert_eq!(docker.docker_usage, DockerUsage::NotRunning);
    assert!(
        probe.df_calls.borrow().is_empty(),
        "a socket behind a link was queried"
    );
}

#[test]
fn dot_and_dot_dot_profile_names_never_widen_the_scan() {
    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 4096);
    // Leftover Lima instances whose derived profile names would be `..` and `.`.
    fs::create_dir_all(home.join(".colima/_lima/colima-..")).expect("dotdot instance");
    fs::create_dir_all(home.join(".colima/_lima/colima-.")).expect("dot instance");
    // Data elsewhere in home that a profile resolving to `~/.colima/..` would sweep up.
    write(&home.join("Documents/large.bin"), 1 << 20);

    let runtimes = detect(&home, &FakeProbe::default());
    let profiles: Vec<_> = runtimes
        .iter()
        .map(|runtime| runtime.profile.as_deref())
        .collect();
    assert_eq!(profiles, vec![Some("default")]);
    for runtime in &runtimes {
        for path in &runtime.data_paths {
            assert!(
                path.components().all(|component| matches!(
                    component,
                    std::path::Component::Normal(_) | std::path::Component::RootDir
                )),
                "non-normal component in {path:?}"
            );
        }
        assert!(
            runtime.disk_bytes < 1 << 20,
            "home data was counted: {}",
            runtime.disk_bytes
        );
    }
}

#[test]
fn an_unreadable_data_root_is_kept_and_marked_incomplete() {
    use std::os::unix::fs::PermissionsExt;

    let (_dir, home) = fixture_home();
    colima_profile(&home, "default", "colima", 4096);
    let lima_home = home.join(".colima/_lima");
    fs::set_permissions(&lima_home, fs::Permissions::from_mode(0o000)).expect("lock");

    let locked = detect(&home, &FakeProbe::default());
    fs::set_permissions(&lima_home, fs::Permissions::from_mode(0o755)).expect("unlock");

    assert_eq!(locked.len(), 1);
    assert!(
        locked[0].data_paths.contains(&lima_home.join("colima")),
        "an unreadable root was silently dropped: {:?}",
        locked[0].data_paths
    );
    assert!(!locked[0].disk_complete);

    let readable = detect(&home, &FakeProbe::default());
    assert!(readable[0].disk_complete);
}

#[test]
fn the_system_probe_only_reports_single_existing_processes_as_alive() {
    let probe = SystemProbe::with_docker_cli(None);

    // 0 and negative values address process groups or every process; never a single pid.
    for pid in [0, -1, -2, i32::MIN] {
        assert!(!probe.process_alive(pid), "pid {pid} reported alive");
    }

    assert!(probe.process_alive(std::process::id() as i32));
    // launchd is owned by root: `kill(1, 0)` fails with EPERM, which still means alive.
    assert!(probe.process_alive(1));

    let mut child = std::process::Command::new("/usr/bin/true")
        .spawn()
        .expect("spawn");
    let pid = child.id() as i32;
    child.wait().expect("reap");
    assert!(!probe.process_alive(pid), "a reaped pid reported alive");
}
