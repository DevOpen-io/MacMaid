use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;
use sysinfo::{Pid, ProcessesToUpdate, System};

pub const GROWTH_WINDOW_SECONDS: u64 = 120;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub executable: String,
    pub application: Option<String>,
    pub rss_bytes: u64,
    pub cpu_percent: f32,
    pub category: String,
    pub is_protected: bool,
    pub growth_bytes_per_sec: f64,
    pub start_time: u64,
    pub uid: Option<u32>,
}

struct ProcessHistory {
    start_time: u64,
    samples: Vec<(Instant, u64)>,
}

pub struct MemoryService {
    system: Mutex<System>,
    history: Mutex<HashMap<u32, ProcessHistory>>,
    protected_names: HashSet<&'static str>,
}

impl Default for MemoryService {
    fn default() -> Self {
        let mut sys = System::new_all();
        sys.refresh_all();

        let protected_names = [
            "launchd",
            "kernel_task",
            "WindowServer",
            "loginwindow",
            "Finder",
            "Dock",
            "SystemUIServer",
            "Terminal",
            "iTerm2",
            "MacMaid",
            "macmaid",
            "macmaid-gui",
            "syslogd",
            "opendirectoryd",
            "diskarbitrationd",
            "ssh-agent",
            "gpg-agent",
            "securityd",
            "trustd",
            "cfprefsd",
            "distnoted",
            "UserEventAgent",
            "NotificationCenter",
            "ControlCenter",
            "Spotlight",
            "mds",
            "mds_stores",
            "bird",
            "cloudd",
            "nsurlsessiond",
            "Keychain Access",
            "System Settings",
        ]
        .into_iter()
        .collect();

        Self {
            system: Mutex::new(sys),
            history: Mutex::new(HashMap::new()),
            protected_names,
        }
    }
}

impl MemoryService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> Vec<ProcessInfo> {
        let mut sys = self
            .system
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        sys.refresh_processes(ProcessesToUpdate::All, true);

        let now = Instant::now();
        let mut history = self
            .history
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        // Prune old history entries
        history.retain(|_, entry| {
            entry
                .samples
                .retain(|(t, _)| now.duration_since(*t).as_secs() <= GROWTH_WINDOW_SECONDS);
            !entry.samples.is_empty()
        });

        let mut results = Vec::new();
        let current_uid = unsafe { libc::getuid() };

        for (pid, proc_) in sys.processes() {
            let raw_pid = pid.as_u32();
            if raw_pid == 0 {
                continue;
            }

            let name = proc_.name().to_string_lossy().to_string();
            let exe = proc_
                .exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            let rss = proc_.memory();
            let cpu = proc_.cpu_usage();
            let ppid = proc_.parent().map(|p| p.as_u32()).unwrap_or(0);
            let start_time = proc_.start_time();

            // A reused PID must never inherit another process's growth history.
            let entry = history.entry(raw_pid).or_insert_with(|| ProcessHistory {
                start_time,
                samples: Vec::new(),
            });
            if entry.start_time != start_time {
                entry.start_time = start_time;
                entry.samples.clear();
            }
            entry.samples.push((now, rss));

            let growth_rate = if entry.samples.len() >= 3 {
                let first = entry.samples.first().expect("non-empty history");
                let last = entry.samples.last().expect("non-empty history");
                let dur = last.0.duration_since(first.0).as_secs_f64();
                if dur > 1.0 {
                    (last.1 as f64 - first.1 as f64) / dur
                } else {
                    0.0
                }
            } else {
                0.0
            };

            let uid = proc_.user_id().map(|u| **u);
            let is_protected = raw_pid == 1
                || raw_pid == std::process::id()
                || is_protected_process(&self.protected_names, &name, &exe)
                || uid.is_none_or(|process_uid| process_uid != current_uid);

            let category = if is_protected {
                "protected"
            } else if exe.contains(".app/Contents/") {
                "applications"
            } else if exe.contains("/node")
                || exe.contains("/cargo")
                || exe.contains("/rust")
                || exe.contains("/python")
                || exe.contains("/git")
            {
                "developer"
            } else if exe.contains("flutter") || exe.contains("dart") {
                "flutter"
            } else if rss > 500 * 1024 * 1024 {
                "high"
            } else {
                "system"
            };

            let application = application_name_for_executable(&exe);

            results.push(ProcessInfo {
                pid: raw_pid,
                ppid,
                name,
                executable: exe,
                application,
                rss_bytes: rss,
                cpu_percent: cpu,
                category: category.into(),
                is_protected,
                growth_bytes_per_sec: growth_rate,
                start_time,
                uid,
            });
        }

        results.sort_by_key(|a| std::cmp::Reverse(a.rss_bytes));
        results
    }

    /// Sends exactly one reviewed signal. A graceful request never escalates to SIGKILL.
    pub fn terminate_process_checked(
        &self,
        pid: u32,
        expected_start_time: Option<u64>,
        expected_executable: Option<&str>,
        force: bool,
    ) -> Result<(), String> {
        if pid <= 1 {
            return Err("Cannot terminate system root PID 1".into());
        }
        if pid == std::process::id() {
            return Err("Cannot terminate MacMaid self process".into());
        }

        let current_uid = unsafe { libc::getuid() };
        if current_uid == 0 {
            return Err("MacMaid must run as a normal user, never as root".into());
        }

        {
            let mut sys = self
                .system
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
            let proc_ = sys
                .process(Pid::from_u32(pid))
                .ok_or_else(|| format!("Process with PID {pid} not found"))?;
            let name = proc_.name().to_string_lossy();
            let exe = proc_
                .exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();

            if is_protected_process(&self.protected_names, &name, &exe) {
                return Err(format!(
                    "Process '{name}' is protected and cannot be terminated"
                ));
            }
            // Without an executable path the process identity cannot be compared with the one
            // that was reviewed, so no signal is sent.
            if exe.is_empty() {
                return Err(format!(
                    "The executable of process '{name}' (PID {pid}) could not be read; its identity cannot be verified"
                ));
            }

            let proc_uid = proc_.user_id().map(|uid| **uid).ok_or_else(|| {
                format!("Ownership of process '{name}' (PID {pid}) could not be verified")
            })?;
            if proc_uid != current_uid {
                return Err(format!(
                    "Process '{name}' (PID {pid}) belongs to UID {proc_uid}, not current user {current_uid}"
                ));
            }

            if let Some(expected_time) = expected_start_time {
                let actual_time = proc_.start_time();
                if actual_time != expected_time {
                    return Err(format!(
                        "Process identity changed: PID {pid} was recycled (reviewed start {expected_time} != current start {actual_time})"
                    ));
                }
            }
            if let Some(expected_executable) = expected_executable {
                if !expected_executable.is_empty() && exe != expected_executable {
                    return Err(format!(
                        "Process executable changed after review: PID {pid} now runs {exe}"
                    ));
                }
            }
        }

        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        if unsafe { libc::kill(pid as i32, signal) } != 0 {
            return Err(format!(
                "Failed to send {} to PID {pid}: {}",
                if force { "SIGKILL" } else { "SIGTERM" },
                std::io::Error::last_os_error()
            ));
        }

        Ok(())
    }
}

/// Whether a process is protected, by its reported name, by its executable's file name (process
/// names can be shortened by the kernel) or by a system executable location.
pub fn is_protected_process<S: std::hash::BuildHasher>(
    protected_names: &std::collections::HashSet<&'static str, S>,
    name: &str,
    executable: &str,
) -> bool {
    let executable_name = Path::new(executable)
        .file_name()
        .map(|file| file.to_string_lossy().to_string())
        .unwrap_or_default();
    protected_names.contains(name)
        || (!executable_name.is_empty() && protected_names.contains(executable_name.as_str()))
        || executable.starts_with("/System/")
        || executable.contains("/System/Library/")
        || executable.contains("/usr/libexec/")
}

fn application_name_for_executable(executable: &str) -> Option<String> {
    let marker = executable.find(".app/Contents/")?;
    let bundle = &executable[..marker + 4];
    Path::new(bundle)
        .file_name()
        .map(|name| name.to_string_lossy().trim_end_matches(".app").to_string())
}
