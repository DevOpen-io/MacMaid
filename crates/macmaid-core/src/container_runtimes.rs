//! Read-only inventory of local container runtimes: Docker Desktop, OrbStack, Colima and Lima.
//!
//! This module only measures and reports. It never starts, stops or reconfigures a runtime, and
//! nothing it returns can be staged for cleanup: runtime data lives in locations that
//! [`crate::safety::PathSafety`] does not allow and that are listed in
//! [`crate::safety::protected_home_roots`]. Reclaiming space inside a runtime is left to that
//! runtime's own tooling.
//!
//! Disk usage counts allocated blocks (sparse VM disks report what they really occupy), never
//! follows a symlink, and counts every file at most once across all runtimes.
//!
//! When a runtime's Docker socket accepts connections, the Docker CLI is asked for
//! `system df` against that exact socket. A missing CLI, a stopped engine, a timeout or
//! unreadable output are ordinary states, not errors.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::cancellation::CancellationToken;
use crate::safety::dirs_home;
use crate::system::{run_command, CommandResult};

/// How long a single `docker system df` call may run before it is abandoned.
pub const DOCKER_DF_TIMEOUT: Duration = Duration::from_secs(10);

/// OrbStack's App Group container. Source: OrbStack FAQ (docs.orbstack.dev/faq), which names
/// `~/Library/Group Containers/HUAQ24HBR6.dev.orbstack/data` as the data location.
const ORBSTACK_GROUP_CONTAINER: &str = "Library/Group Containers/HUAQ24HBR6.dev.orbstack/data";
/// Inferred from the OrbStack FAQ, whose error example names `unix://.orbstack/run/docker.sock`
/// relative to the home folder; not verified on an OrbStack install.
const ORBSTACK_DOCKER_SOCKET: &str = ".orbstack/run/docker.sock";
/// Source: Docker Desktop Mac FAQ (`Docker.raw` lives in `.../Data/vms/0/data`).
const DOCKER_DESKTOP_VMS: &str = "Library/Containers/com.docker.docker/Data/vms";
/// Source: Docker Desktop permission requirements (per-user socket `~/.docker/run/docker.sock`).
const DOCKER_DESKTOP_SOCKET: &str = ".docker/run/docker.sock";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RuntimeKind {
    DockerDesktop,
    OrbStack,
    Colima,
    Lima,
}

impl RuntimeKind {
    /// Product name; a stable English catalog key for the desktop UI.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::DockerDesktop => "Docker Desktop",
            Self::OrbStack => "OrbStack",
            Self::Colima => "Colima",
            Self::Lima => "Lima",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeState {
    Running,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockerResourceKind {
    Images,
    Containers,
    LocalVolumes,
    BuildCache,
}

impl DockerResourceKind {
    fn from_docker_type(value: &str) -> Option<Self> {
        match value.trim() {
            "Images" => Some(Self::Images),
            "Containers" => Some(Self::Containers),
            "Local Volumes" => Some(Self::LocalVolumes),
            "Build Cache" => Some(Self::BuildCache),
            _ => None,
        }
    }

    /// Stable English catalog key for the desktop UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::Images => "Images",
            Self::Containers => "Containers",
            Self::LocalVolumes => "Local Volumes",
            Self::BuildCache => "Build Cache",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockerResourceUsage {
    pub kind: DockerResourceKind,
    pub total_count: Option<u64>,
    pub active: Option<u64>,
    pub size_bytes: u64,
    pub reclaimable_bytes: u64,
}

/// What the Docker engine of one runtime reported, or why it reported nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockerUsage {
    /// The runtime's Docker socket does not accept connections; only disk usage is known.
    NotRunning,
    /// No Docker CLI was found in the fixed install locations.
    CliMissing,
    /// The CLI failed, timed out, was cancelled or printed output that could not be read.
    Unreadable,
    Available(Vec<DockerResourceUsage>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerRuntime {
    pub kind: RuntimeKind,
    /// Colima profile or Lima instance name; `None` for single-instance runtimes.
    pub profile: Option<String>,
    /// Real (non-symlink) directories whose contents make up `disk_bytes`.
    pub data_paths: Vec<PathBuf>,
    /// Allocated bytes on the host, each file counted once across every runtime.
    pub disk_bytes: u64,
    /// `false` when part of the data could not be read, so `disk_bytes` is a lower bound.
    pub disk_complete: bool,
    pub state: RuntimeState,
    pub docker_socket: Option<PathBuf>,
    pub docker_usage: DockerUsage,
}

/// Result of asking the Docker CLI about one socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerQuery {
    CliMissing,
    Completed(CommandResult),
}

/// Host interactions the inventory needs, so tests can substitute them.
pub trait RuntimeProbe {
    /// Whether a Unix socket at `socket` accepts a connection right now.
    fn socket_accepts(&self, socket: &Path) -> bool;
    /// Whether a process with `pid` exists.
    fn process_alive(&self, pid: i32) -> bool;
    /// Run `docker system df --format json` against exactly `socket`.
    fn docker_system_df(
        &self,
        socket: &Path,
        cancellation: Option<&CancellationToken>,
    ) -> DockerQuery;
}

/// The real host probe: Unix-socket connect, `kill(pid, 0)` and the Docker CLI.
pub struct SystemProbe {
    docker_cli: Option<PathBuf>,
}

impl SystemProbe {
    /// Resolves the Docker CLI from fixed install locations, because an app launched from Finder
    /// does not inherit the login shell's `PATH`.
    pub fn new(home: &Path) -> Self {
        Self {
            docker_cli: resolve_docker_cli(home),
        }
    }

    pub fn with_docker_cli(docker_cli: Option<PathBuf>) -> Self {
        Self { docker_cli }
    }
}

impl RuntimeProbe for SystemProbe {
    fn socket_accepts(&self, socket: &Path) -> bool {
        match std::fs::symlink_metadata(socket) {
            // A symlink is never a runtime socket: connecting would follow it to whatever endpoint
            // the link currently names, which need not be the one the inventory validated.
            Ok(meta) if meta.file_type().is_socket() => {}
            _ => return false,
        }
        std::os::unix::net::UnixStream::connect(socket).is_ok()
    }

    fn process_alive(&self, pid: i32) -> bool {
        // `kill` treats 0 as "my process group" and negative values as process groups or "every
        // process", so only a single positive pid may reach it.
        if pid <= 0 {
            return false;
        }
        // SAFETY: `kill` takes two integers and touches no Rust memory. Signal 0 performs only
        // the existence and permission check and delivers nothing, so no process is affected,
        // and the guard above limits the target to exactly one pid. EPERM means the process
        // exists but belongs to another user, which still counts as alive.
        let result = unsafe { libc::kill(pid, 0) };
        result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }

    fn docker_system_df(
        &self,
        socket: &Path,
        cancellation: Option<&CancellationToken>,
    ) -> DockerQuery {
        let Some(cli) = self.docker_cli.as_ref() else {
            return DockerQuery::CliMissing;
        };
        let host = format!("unix://{}", socket.display());
        DockerQuery::Completed(run_command(
            &cli.to_string_lossy(),
            &["--host", &host, "system", "df", "--format", "json"],
            DOCKER_DF_TIMEOUT,
            cancellation,
        ))
    }
}

/// The Docker CLI from the fixed install locations only.
///
/// `PATH` is deliberately not consulted: the CLI is asked for read-only `system df` output, but a
/// binary named `docker` earlier in the environment must not be able to answer for a runtime.
pub fn resolve_docker_cli(home: &Path) -> Option<PathBuf> {
    [
        PathBuf::from("/opt/homebrew/bin/docker"),
        PathBuf::from("/usr/local/bin/docker"),
        home.join(".docker/bin/docker"),
        PathBuf::from("/Applications/Docker.app/Contents/Resources/bin/docker"),
        home.join(".orbstack/bin/docker"),
        PathBuf::from("/Applications/OrbStack.app/Contents/MacOS/xbin/docker"),
    ]
    .into_iter()
    .find(|candidate| docker_candidate_allowed(home, candidate))
}

/// Accept a fixed Docker CLI path only when it is an executable whose resolved target stays in an
/// expected installation prefix. This allows the standard Homebrew and Docker Desktop symlinks
/// without letting an arbitrary link at the fixed path execute something unrelated.
fn docker_candidate_allowed(home: &Path, candidate: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if !candidate
        .metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    {
        return false;
    }
    let Ok(target) = std::fs::canonicalize(candidate) else {
        return false;
    };
    let roots = [
        PathBuf::from("/opt/homebrew"),
        PathBuf::from("/usr/local"),
        PathBuf::from("/Applications/Docker.app"),
        PathBuf::from("/Applications/OrbStack.app"),
        home.join(".docker"),
        home.join(".orbstack"),
    ];
    roots.into_iter().any(|root| {
        std::fs::canonicalize(&root)
            .map(|root| target.starts_with(root))
            .unwrap_or_else(|_| target.starts_with(root))
    })
}

pub struct ContainerRuntimeInventory;

impl ContainerRuntimeInventory {
    /// Inventory the current user's runtimes with the real host probe.
    pub fn scan(cancellation: Option<&CancellationToken>) -> Result<Vec<ContainerRuntime>, String> {
        let Some(home) = dirs_home() else {
            return Ok(Vec::new());
        };
        let probe = SystemProbe::new(&home);
        Self::detect(&home, &probe, cancellation)
    }

    /// Inventory the runtimes below `home`. A cancelled inventory is an error, never a partial
    /// success.
    pub fn detect(
        home: &Path,
        probe: &dyn RuntimeProbe,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Vec<ContainerRuntime>, String> {
        let mut layouts = Vec::new();
        layouts.extend(docker_desktop_layout(home));
        layouts.extend(orbstack_layout(home));
        layouts.extend(colima_layouts(home));
        layouts.extend(lima_layouts(home));

        // Discovery only lists and returns paths whose every component below `home` is a real
        // directory. This boundary re-checks that before anything is measured or probed, so a
        // symlinked ancestor can neither widen the walk nor point a probe at another process.
        let inside_home = |path: &Path| measurable_root(home, path);
        let probe_target_inside_home = |path: &Path| no_symlinked_component(home, path);
        for layout in &mut layouts {
            layout.data_paths.retain(|path| inside_home(path));
            layout.docker_socket = layout
                .docker_socket
                .take()
                .filter(|p| probe_target_inside_home(p));
            layout.pid_file = layout
                .pid_file
                .take()
                .filter(|p| probe_target_inside_home(p));
        }
        layouts.retain(|layout| !layout.data_paths.is_empty());

        let mut counted = HashSet::new();
        let mut runtimes = Vec::with_capacity(layouts.len());
        for layout in layouts {
            check_cancelled(cancellation)?;
            let (disk_bytes, disk_complete) =
                measure(&layout.data_paths, &mut counted, cancellation);
            check_cancelled(cancellation)?;

            let socket_up = layout
                .docker_socket
                .as_deref()
                .is_some_and(|socket| probe.socket_accepts(socket));
            let vm_up = layout
                .pid_file
                .as_deref()
                .and_then(read_pid)
                .is_some_and(|pid| probe.process_alive(pid));
            let state = if socket_up || vm_up {
                RuntimeState::Running
            } else {
                RuntimeState::Stopped
            };

            let docker_usage = match layout.docker_socket.as_deref() {
                Some(socket) if socket_up => match probe.docker_system_df(socket, cancellation) {
                    DockerQuery::CliMissing => DockerUsage::CliMissing,
                    DockerQuery::Completed(result) => {
                        check_cancelled(cancellation)?;
                        if result.succeeded() {
                            parse_docker_system_df(&result.stdout)
                                .map(DockerUsage::Available)
                                .unwrap_or(DockerUsage::Unreadable)
                        } else {
                            DockerUsage::Unreadable
                        }
                    }
                },
                _ => DockerUsage::NotRunning,
            };

            runtimes.push(ContainerRuntime {
                kind: layout.kind,
                profile: layout.profile,
                data_paths: layout.data_paths,
                disk_bytes,
                disk_complete,
                state,
                docker_socket: layout.docker_socket,
                docker_usage,
            });
        }
        Ok(runtimes)
    }
}

fn check_cancelled(cancellation: Option<&CancellationToken>) -> Result<(), String> {
    if cancellation.is_some_and(CancellationToken::is_cancelled) {
        Err("container runtime scan cancelled".into())
    } else {
        Ok(())
    }
}

struct RuntimeLayout {
    kind: RuntimeKind,
    profile: Option<String>,
    data_paths: Vec<PathBuf>,
    docker_socket: Option<PathBuf>,
    pid_file: Option<PathBuf>,
}

/// Whether every component of `path` below `home`, including `path` itself, is a real
/// directory rather than a symlink. A path outside `home` is rejected.
fn no_symlink_below(home: &Path, path: &Path) -> bool {
    check_below(home, path) == RootCheck::Real
}

/// What a candidate data root below `home` turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RootCheck {
    /// Every component below `home` is a real directory.
    Real,
    /// Missing, a symlink, not a directory, outside `home`, or spelled with `.`/`..`.
    Rejected,
    /// A component's metadata could not be read; the root may hold data that cannot be measured.
    Unreadable,
}

fn check_below(home: &Path, path: &Path) -> RootCheck {
    let Ok(relative) = path.strip_prefix(home) else {
        return RootCheck::Rejected;
    };
    let mut current = home.to_path_buf();
    for component in relative.components() {
        // `.` and `..` could resolve to `home` itself or above it.
        let std::path::Component::Normal(name) = component else {
            return RootCheck::Rejected;
        };
        current.push(name);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => return RootCheck::Rejected,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return RootCheck::Rejected
            }
            Err(_) => return RootCheck::Unreadable,
        }
    }
    RootCheck::Real
}

/// A data root kept for measurement: a real directory, or one whose metadata could not be read
/// so that `measure` reports the runtime as incomplete instead of silently dropping it.
fn measurable_root(home: &Path, path: &Path) -> bool {
    matches!(
        check_below(home, path),
        RootCheck::Real | RootCheck::Unreadable
    )
}

/// Whether `path` lies below `home` with no existing component below `home` being a symlink.
/// Components that do not exist yet are accepted: nothing can be followed through them, and a
/// probe of a missing socket or pid file simply finds nothing. Used for probe targets, which
/// need not exist; data roots must exist and use [`no_symlink_below`].
fn no_symlinked_component(home: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(home) else {
        return false;
    };
    // Checked for the whole path up front: the walk below stops at the first missing
    // component, and a `..` after it must not be accepted unseen.
    if !relative
        .components()
        .all(|component| matches!(component, std::path::Component::Normal(_)))
    {
        return false;
    }
    let mut current = home.to_path_buf();
    for component in relative.components() {
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => return false,
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => return false,
        }
    }
    true
}

/// A directory that exists and is not itself a symlink.
fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir())
}

/// The candidate data roots worth measuring: real directories reached without a symlinked
/// component below `home`, plus roots whose metadata could not be read (measured as incomplete).
fn real_dirs(home: &Path, paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter(|path| measurable_root(home, path))
        .collect()
}

/// Names of the real subdirectories of `dir`, excluding `_`- and `.`-prefixed entries. A `dir`
/// reached through a symlinked component below `home` is never listed.
fn instance_names(home: &Path, dir: &Path) -> BTreeSet<String> {
    if !no_symlink_below(home, dir) {
        return BTreeSet::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return BTreeSet::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('_') && !name.starts_with('.'))
        .collect()
}

fn read_pid(path: &Path) -> Option<i32> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > 64 {
        return None;
    }
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn docker_desktop_layout(home: &Path) -> Option<RuntimeLayout> {
    let data_paths = real_dirs(home, [home.join(DOCKER_DESKTOP_VMS)]);
    if data_paths.is_empty() {
        return None;
    }
    Some(RuntimeLayout {
        kind: RuntimeKind::DockerDesktop,
        profile: None,
        data_paths,
        docker_socket: Some(home.join(DOCKER_DESKTOP_SOCKET)),
        pid_file: None,
    })
}

fn orbstack_layout(home: &Path) -> Option<RuntimeLayout> {
    let data_paths = real_dirs(
        home,
        [home.join(ORBSTACK_GROUP_CONTAINER), home.join(".orbstack")],
    );
    if data_paths.is_empty() {
        return None;
    }
    Some(RuntimeLayout {
        kind: RuntimeKind::OrbStack,
        profile: None,
        data_paths,
        docker_socket: Some(home.join(ORBSTACK_DOCKER_SOCKET)),
        pid_file: None,
    })
}

/// Colima keeps one config directory per profile (`~/.colima/<profile>`) and one Lima instance
/// per profile inside its private Lima home (`~/.colima/_lima/colima` for `default`,
/// `~/.colima/_lima/colima-<profile>` otherwise) with its data disk in `_lima/_disks/<instance>`.
fn colima_layouts(home: &Path) -> Vec<RuntimeLayout> {
    let colima_home = [home.join(".colima"), home.join(".config/colima")]
        .into_iter()
        .find(|candidate| no_symlink_below(home, candidate));
    let Some(colima_home) = colima_home else {
        return Vec::new();
    };
    let lima_home = colima_home.join("_lima");

    // A profile directory is recognised by its `colima.yaml`; an instance left behind in the
    // Lima home without its profile directory is still reported so its disk is not hidden.
    let mut profiles: BTreeSet<String> = instance_names(home, &colima_home)
        .into_iter()
        .filter(|name| real_file(&colima_home.join(name).join("colima.yaml")))
        .collect();
    for instance in instance_names(home, &lima_home) {
        if let Some(profile) = colima_profile_for_instance(&instance) {
            profiles.insert(profile);
        }
    }

    profiles
        .into_iter()
        .map(|profile| {
            let instance = colima_instance_for_profile(&profile);
            let config_dir = colima_home.join(&profile);
            let instance_dir = lima_home.join(&instance);
            RuntimeLayout {
                kind: RuntimeKind::Colima,
                data_paths: real_dirs(
                    home,
                    [
                        config_dir.clone(),
                        instance_dir.clone(),
                        lima_home.join("_disks").join(&instance),
                    ],
                ),
                docker_socket: Some(config_dir.join("docker.sock")),
                pid_file: Some(instance_dir.join("ha.pid")),
                profile: Some(profile),
            }
        })
        .collect()
}

fn real_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

/// Colima's Lima instance name for a profile (Colima `config/profile.go`: `default` maps to
/// `colima`, any other profile `p` maps to `colima-p`).
fn colima_instance_for_profile(profile: &str) -> String {
    if profile == "default" {
        "colima".into()
    } else {
        format!("colima-{profile}")
    }
}

fn colima_profile_for_instance(instance: &str) -> Option<String> {
    if instance == "colima" {
        return Some("default".into());
    }
    instance
        .strip_prefix("colima-")
        .filter(|profile| is_plain_name(profile))
        .map(str::to_string)
}

/// A single ordinary path component: not empty, `.`, `..`, and without a separator, so joining it
/// can never climb to `home` or above.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/')
}

/// Plain Lima instances in `~/.lima/<instance>`, each recognised by its `lima.yaml`. Additional
/// disks in `~/.lima/_disks/<disk>` are attributed to the instance their `in_use_by` link names.
/// Lima removes that link when an instance stops while the disk keeps its data, so disks with
/// no current owner are reported together as one entry without a profile instead of vanishing.
fn lima_layouts(home: &Path) -> Vec<RuntimeLayout> {
    let lima_home = home.join(".lima");
    if !no_symlink_below(home, &lima_home) {
        return Vec::new();
    }
    let instances: BTreeSet<String> = instance_names(home, &lima_home)
        .into_iter()
        .filter(|name| real_file(&lima_home.join(name).join("lima.yaml")))
        .collect();
    let disks_dir = lima_home.join("_disks");
    let mut disks: Vec<(String, PathBuf)> = Vec::new();
    let mut unattached: Vec<PathBuf> = Vec::new();
    for disk in instance_names(home, &disks_dir) {
        let disk_dir = disks_dir.join(&disk);
        let owner = std::fs::read_link(disk_dir.join("in_use_by"))
            .ok()
            .and_then(|link| link.file_name()?.to_str().map(str::to_string))
            .filter(|owner| instances.contains(owner));
        match owner {
            Some(owner) => disks.push((owner, disk_dir)),
            None => unattached.push(disk_dir),
        }
    }

    let mut layouts: Vec<RuntimeLayout> = instances
        .into_iter()
        .map(|instance| {
            let instance_dir = lima_home.join(&instance);
            let mut paths = vec![instance_dir.clone()];
            paths.extend(
                disks
                    .iter()
                    .filter(|(owner, _)| *owner == instance)
                    .map(|(_, dir)| dir.clone()),
            );
            RuntimeLayout {
                kind: RuntimeKind::Lima,
                data_paths: real_dirs(home, paths),
                docker_socket: Some(instance_dir.join("sock/docker.sock")),
                pid_file: Some(instance_dir.join("ha.pid")),
                profile: Some(instance),
            }
        })
        .collect();
    let unattached = real_dirs(home, unattached);
    if !unattached.is_empty() {
        layouts.push(RuntimeLayout {
            kind: RuntimeKind::Lima,
            profile: None,
            data_paths: unattached,
            docker_socket: None,
            pid_file: None,
        });
    }
    layouts
}

/// Allocated bytes below `roots`, without following symlinks and skipping any file already in
/// `counted`, so nested roots and hard links shared between runtimes are counted once.
///
/// Returns the readable total and whether every entry could be read; an unreadable directory or
/// file makes the total a lower bound rather than silently presenting it as complete.
/// Only allocated blocks count: a fully sparse disk image occupies nothing on the host.
fn measure(
    roots: &[PathBuf],
    counted: &mut HashSet<(u64, u64)>,
    cancellation: Option<&CancellationToken>,
) -> (u64, bool) {
    let mut total = 0u64;
    let mut complete = true;
    for root in roots {
        if !real_dir(root) {
            complete = false;
            continue;
        }
        for entry in walkdir::WalkDir::new(root).follow_links(false) {
            if cancellation.is_some_and(CancellationToken::is_cancelled) {
                return (total, false);
            }
            let Ok(entry) = entry else {
                complete = false;
                continue;
            };
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                complete = false;
                continue;
            };
            if !meta.file_type().is_file() {
                continue;
            }
            if counted.insert((meta.dev(), meta.ino())) {
                total = total.saturating_add(meta.blocks().saturating_mul(512));
            }
        }
    }
    (total, complete)
}

/// Parse `docker system df --format json`.
///
/// The Docker CLI prints one JSON object per line with string fields such as
/// `{"Type":"Images","TotalCount":"5","Active":"2","Size":"16.43MB","Reclaimable":"11.63MB (70%)"}`.
/// A JSON array of the same objects and numeric fields are accepted too. Unknown `Type` rows are
/// skipped. Returns `None` for empty output, any line that is not a JSON object, or when no row
/// can be read.
pub fn parse_docker_system_df(output: &str) -> Option<Vec<DockerResourceUsage>> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rows: Vec<serde_json::Value> = if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<serde_json::Value>>(trimmed).ok()?
    } else {
        trimmed
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(serde_json::from_str::<serde_json::Value>)
            .collect::<Result<_, _>>()
            .ok()?
    };

    let mut usage = Vec::new();
    for row in &rows {
        let object = row.as_object()?;
        let Some(kind) = object
            .get("Type")
            .and_then(serde_json::Value::as_str)
            .and_then(DockerResourceKind::from_docker_type)
        else {
            continue;
        };
        let Some(size_bytes) = object.get("Size").and_then(json_bytes) else {
            continue;
        };
        let reclaimable_bytes = object
            .get("Reclaimable")
            .and_then(json_bytes)
            .unwrap_or(0)
            .min(size_bytes);
        usage.push(DockerResourceUsage {
            kind,
            total_count: object.get("TotalCount").and_then(json_count),
            active: object.get("Active").and_then(json_count),
            size_bytes,
            reclaimable_bytes,
        });
    }
    if usage.is_empty() {
        None
    } else {
        Some(usage)
    }
}

fn json_count(value: &serde_json::Value) -> Option<u64> {
    match value {
        serde_json::Value::Number(number) => number.as_u64(),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn json_bytes(value: &serde_json::Value) -> Option<u64> {
    match value {
        serde_json::Value::Number(number) => number.as_u64(),
        serde_json::Value::String(text) => parse_human_size(text),
        _ => None,
    }
}

/// Parse a Docker human size such as `0B`, `16.43MB`, `1.2kB` or `11.63MB (70%)`. Docker uses
/// decimal units; binary `KiB`-style suffixes are accepted as well.
pub fn parse_human_size(text: &str) -> Option<u64> {
    let value = text.split('(').next()?.trim();
    let split = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let number: f64 = number.parse().ok()?;
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    let multiplier: f64 = match unit.trim().to_ascii_uppercase().as_str() {
        "" | "B" => 1.0,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "PB" => 1e15,
        "KIB" => 1024.0,
        "MIB" => 1024.0 * 1024.0,
        "GIB" => 1024.0 * 1024.0 * 1024.0,
        "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((number * multiplier).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_sizes_use_docker_decimal_units() {
        assert_eq!(parse_human_size("0B"), Some(0));
        assert_eq!(parse_human_size("1.5kB"), Some(1_500));
        assert_eq!(parse_human_size("16.43MB"), Some(16_430_000));
        assert_eq!(parse_human_size("11.63MB (70%)"), Some(11_630_000));
        assert_eq!(parse_human_size("2GB"), Some(2_000_000_000));
        assert_eq!(parse_human_size("1KiB"), Some(1024));
        assert_eq!(parse_human_size("lots"), None);
        assert_eq!(parse_human_size("12XB"), None);
        assert_eq!(parse_human_size(""), None);
    }

    #[test]
    fn colima_profile_and_instance_names_round_trip() {
        assert_eq!(colima_instance_for_profile("default"), "colima");
        assert_eq!(colima_instance_for_profile("work"), "colima-work");
        assert_eq!(
            colima_profile_for_instance("colima"),
            Some("default".into())
        );
        assert_eq!(
            colima_profile_for_instance("colima-work"),
            Some("work".into())
        );
        assert_eq!(colima_profile_for_instance("colima-"), None);
        assert_eq!(colima_profile_for_instance("other"), None);
    }

    #[test]
    fn probe_targets_with_dot_components_are_rejected_even_past_a_missing_component() {
        let home = tempfile::tempdir().expect("home");
        let home = std::fs::canonicalize(home.path()).expect("canonical home");
        std::fs::create_dir_all(home.join("present")).expect("dir");

        // Ordinary targets, existing or not, are accepted.
        assert!(no_symlinked_component(
            &home,
            &home.join("present/docker.sock")
        ));
        assert!(no_symlinked_component(
            &home,
            &home.join("missing/docker.sock")
        ));
        // `Path::components` drops an inner `.`, so it names the same harmless target.
        assert!(no_symlinked_component(
            &home,
            &home.join("missing/./docker.sock")
        ));
        // A `..` anywhere is rejected, including after a missing component where the existence
        // walk would already have stopped.
        for target in [
            "missing/../../outside.sock",
            "missing/deeper/../../../outside.sock",
            "present/../docker.sock",
            "../outside.sock",
        ] {
            assert!(
                !no_symlinked_component(&home, &home.join(target)),
                "accepted {target}"
            );
        }
    }
}

#[cfg(test)]
mod docker_resolution_tests {
    use super::docker_candidate_allowed;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_docker_symlink_must_resolve_inside_an_expected_prefix() {
        let home = tempfile::tempdir().expect("home");
        let internal = home.path().join(".docker/bin/docker");
        std::fs::create_dir_all(internal.parent().expect("parent")).expect("bin");
        std::fs::write(&internal, "#!/bin/sh\nexit 0\n").expect("docker");
        std::fs::set_permissions(&internal, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let fixed = home.path().join("docker-link");
        std::os::unix::fs::symlink(&internal, &fixed).expect("symlink");
        assert!(docker_candidate_allowed(home.path(), &fixed));

        let outside = tempfile::tempdir().expect("outside");
        let foreign = outside.path().join("docker");
        std::fs::write(&foreign, "#!/bin/sh\nexit 0\n").expect("foreign");
        std::fs::set_permissions(&foreign, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let escape = home.path().join("docker-escape");
        std::os::unix::fs::symlink(&foreign, &escape).expect("escape");
        assert!(!docker_candidate_allowed(home.path(), &escape));
    }
}
