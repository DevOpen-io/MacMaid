use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;
use sysinfo::{Pid, ProcessesToUpdate, System};

/// One sample every five seconds, over a ten-minute growth window. A process must be watched for
/// the whole window before a growth number is reported, so a short spike can never be presented
/// as sustained growth.
pub const SAMPLE_INTERVAL_SECONDS: u64 = 5;
pub const GROWTH_WINDOW_SECONDS: u64 = 10 * 60;
pub const HISTORY_RETENTION_SECONDS: u64 = GROWTH_WINDOW_SECONDS + 2 * SAMPLE_INTERVAL_SECONDS;
pub const GROWTH_BUCKET_COUNT: usize = 10;
pub const GROWTH_REQUIRED_INCREASING_BUCKETS: usize = 7;
pub const GROWTH_MINIMUM_BYTES: u64 = 256 * 1024 * 1024;
pub const GROWTH_MINIMUM_RATIO: f64 = 0.25;
pub const GROWTH_WINDOW_TOLERANCE_SECONDS: u64 = 5;
pub const MAX_UI_HISTORY_POINTS: usize = 121;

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
    /// Outermost `.app` bundle containing the executable, for grouping and the parent icon.
    pub bundle_path: Option<String>,
    /// Median change across the ten-minute window, once the window is complete.
    pub growth_bytes: Option<i64>,
    pub growing: bool,
    pub history_ready: bool,
    pub growth_window_seconds: u64,
    pub growth_elapsed_seconds: u64,
    pub growth_remaining_seconds: u64,
    /// Downsampled resident-memory history, oldest first, for the row sparkline and detail graph.
    pub memory_history: Vec<u64>,
}

/// Result of the ten-minute growth detector.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GrowthStats {
    pub bytes: Option<i64>,
    pub growing: bool,
    pub ready: bool,
    pub elapsed_seconds: u64,
    pub remaining_seconds: u64,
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
            // A manual refresh inside the sampling interval must not add a second sample, or the
            // ten-minute buckets would be weighted by how often the user clicked.
            let should_sample = entry.samples.last().is_none_or(|(last, _)| {
                now.duration_since(*last).as_secs() >= SAMPLE_INTERVAL_SECONDS
            });
            if should_sample {
                entry.samples.push((now, rss));
            }
            entry
                .samples
                .retain(|(t, _)| now.duration_since(*t).as_secs() <= HISTORY_RETENTION_SECONDS);

            let growth = compute_growth(&entry.samples, now);
            let memory_history: Vec<u64> = entry
                .samples
                .iter()
                .rev()
                .take(MAX_UI_HISTORY_POINTS)
                .rev()
                .map(|(_, bytes)| *bytes)
                .collect();

            let uid = proc_.user_id().map(|u| **u);
            let is_protected = raw_pid == 1
                || raw_pid == std::process::id()
                || is_protected_process(&self.protected_names, &name, &exe)
                || uid.is_none_or(|process_uid| process_uid != current_uid);

            let bundle_path = bundle_root(&exe);
            let application = bundle_path
                .as_deref()
                .and_then(|bundle| Path::new(bundle).file_stem())
                .map(|name| name.to_string_lossy().to_string());
            let category = if is_protected {
                "protected"
            } else if bundle_path.is_some() {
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
                growth_bytes_per_sec: growth.bytes.unwrap_or(0) as f64
                    / GROWTH_WINDOW_SECONDS as f64,
                start_time,
                uid,
                bundle_path,
                growth_bytes: growth.bytes,
                growing: growth.growing,
                history_ready: growth.ready,
                growth_window_seconds: GROWTH_WINDOW_SECONDS,
                growth_elapsed_seconds: growth.elapsed_seconds,
                growth_remaining_seconds: growth.remaining_seconds,
                memory_history,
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

/// Outermost `*.app` bundle containing the executable. Helper frameworks and nested helper
/// bundles still live inside the outer application, so the first boundary wins: a Chrome Helper
/// under `Google Chrome.app/Contents/Frameworks/...` resolves to Google Chrome.
pub fn bundle_root(executable: &str) -> Option<String> {
    let end = executable.find(".app/")?;
    Some(executable[..end + ".app".len()].to_string())
}

/// Ten-minute growth detector.
///
/// The window is divided into ten one-minute buckets and each bucket is reduced to the median of
/// its samples, so one noisy sample cannot make a process look like it is leaking. A number is
/// only reported once every bucket exists and the window is complete; growth requires at least
/// 256 MiB, at least a 25% increase over the first bucket, and seven increasing bucket medians.
pub fn compute_growth(samples: &[(Instant, u64)], now: Instant) -> GrowthStats {
    let window_start = now
        .checked_sub(std::time::Duration::from_secs(GROWTH_WINDOW_SECONDS))
        .unwrap_or(now);
    let window: Vec<(Instant, u64)> = samples
        .iter()
        .copied()
        .filter(|(at, _)| *at >= window_start)
        .collect();
    let Some(&(first_at, _)) = window.first() else {
        return GrowthStats {
            remaining_seconds: GROWTH_WINDOW_SECONDS,
            ..GrowthStats::default()
        };
    };

    let elapsed = now
        .duration_since(first_at)
        .as_secs()
        .min(GROWTH_WINDOW_SECONDS);
    let remaining = GROWTH_WINDOW_SECONDS.saturating_sub(elapsed);

    let mut buckets: Vec<Vec<u64>> = vec![Vec::new(); GROWTH_BUCKET_COUNT];
    for (at, bytes) in &window {
        let offset = at.duration_since(first_at).as_secs() / 60;
        let index = (offset as usize).min(GROWTH_BUCKET_COUNT - 1);
        buckets[index].push(*bytes);
    }
    let ready = elapsed + GROWTH_WINDOW_TOLERANCE_SECONDS >= GROWTH_WINDOW_SECONDS
        && buckets.iter().all(|bucket| !bucket.is_empty());
    if !ready {
        return GrowthStats {
            bytes: None,
            growing: false,
            ready: false,
            elapsed_seconds: elapsed,
            remaining_seconds: remaining,
        };
    }

    let medians: Vec<i64> = buckets
        .iter()
        .map(|bucket| {
            let mut sorted = bucket.clone();
            sorted.sort_unstable();
            if sorted.len() % 2 == 0 {
                let middle = sorted.len() / 2;
                ((sorted[middle - 1] + sorted[middle]) / 2) as i64
            } else {
                sorted[sorted.len() / 2] as i64
            }
        })
        .collect();
    let delta = medians[GROWTH_BUCKET_COUNT - 1] - medians[0];
    let increasing = medians.windows(2).filter(|pair| pair[1] > pair[0]).count();
    let growing = delta >= GROWTH_MINIMUM_BYTES as i64
        && (delta as f64) > (medians[0] as f64) * GROWTH_MINIMUM_RATIO
        && increasing >= GROWTH_REQUIRED_INCREASING_BUCKETS;
    GrowthStats {
        bytes: Some(delta),
        growing,
        ready: true,
        elapsed_seconds: elapsed,
        remaining_seconds: remaining,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn series(now: Instant, values: &[u64]) -> Vec<(Instant, u64)> {
        let count = values.len();
        values
            .iter()
            .enumerate()
            .map(|(index, bytes)| {
                let age = 60 * (count - 1 - index) as u64;
                (now - Duration::from_secs(age), *bytes)
            })
            .collect()
    }

    #[test]
    fn growth_is_not_reported_before_the_window_is_complete() {
        let now = Instant::now();
        let values: Vec<u64> = (0..6)
            .map(|i| 512 * 1024 * 1024 + i * 40 * 1024 * 1024)
            .collect();
        let stats = compute_growth(&series(now, &values), now);
        assert!(!stats.ready);
        assert_eq!(stats.bytes, None);
        assert_eq!(stats.elapsed_seconds, 300);
        assert_eq!(stats.remaining_seconds, 300);
    }

    #[test]
    fn seven_increasing_buckets_over_256_mib_are_sustained_growth() {
        let now = Instant::now();
        let values: Vec<u64> = (0..11)
            .map(|i| 512 * 1024 * 1024 + i * 40 * 1024 * 1024)
            .collect();
        let stats = compute_growth(&series(now, &values), now);
        assert!(stats.ready);
        assert!(stats.growing);
        assert_eq!(stats.bytes, Some(380 * 1024 * 1024));
        assert_eq!(stats.remaining_seconds, 0);
    }

    #[test]
    fn a_flat_series_is_ready_but_not_growing() {
        let now = Instant::now();
        let values = vec![512 * 1024 * 1024; 11];
        let stats = compute_growth(&series(now, &values), now);
        assert!(stats.ready);
        assert!(!stats.growing);
        assert_eq!(stats.bytes, Some(0));
    }

    #[test]
    fn a_short_spike_is_not_sustained_growth() {
        let now = Instant::now();
        let mut values = vec![512 * 1024 * 1024; 11];
        values[9] = 1024 * 1024 * 1024;
        values[10] = 1400 * 1024 * 1024;
        let stats = compute_growth(&series(now, &values), now);
        assert!(stats.ready);
        assert!(!stats.growing);
    }

    #[test]
    fn bundle_root_stops_at_the_outermost_app() {
        assert_eq!(
            bundle_root(
                "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper"
            )
            .as_deref(),
            Some("/Applications/Google Chrome.app")
        );
        assert_eq!(bundle_root("/usr/bin/python3"), None);
    }
}
