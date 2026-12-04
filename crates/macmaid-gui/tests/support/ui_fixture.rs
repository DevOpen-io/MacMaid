//! Deterministic populated view state shared by the headless layout tests and the
//! developer-only screenshot harness. Nothing here scans the real filesystem.

use macmaid_core::apps::{AppComponent, AppOwnership, InstalledApplication};
use macmaid_core::container_runtimes::{
    ContainerRuntime, DockerResourceKind, DockerResourceUsage, DockerUsage, RuntimeKind,
    RuntimeState,
};
use macmaid_core::developer::DeveloperSection;
use macmaid_core::duplicates::DuplicateGroup;
use macmaid_core::large_files::LargeOldFile;
use macmaid_core::purge::ProjectArtifact;
use macmaid_gui::app_icons::{BundleIconPixels, ICON_TEXTURE_EDGE};
use macmaid_gui::views::app_uninstaller::AppUninstallerViewState;
use macmaid_gui::views::developer::DeveloperStorageViewState;
use macmaid_gui::views::duplicates::DuplicateFinderViewState;
use macmaid_gui::views::large_files::LargeFilesViewState;
use macmaid_gui::views::project_purge::ProjectPurgeViewState;
use std::collections::HashSet;
use std::path::PathBuf;

type ApplicationSeed<'a> = (&'a str, &'a str, &'a str, u64, Option<&'a str>, bool);

/// Long English and Turkish names, long paths, and every bundle living outside the
/// default `/Applications` root the uninstaller scans in production.
pub fn installed_applications() -> Vec<InstalledApplication> {
    let entries: [ApplicationSeed; 28] = [
        (
            "Adobe Creative Cloud Experience Manager",
            "com.adobe.acc.installer",
            "6.4.0.415",
            2_612_345_678,
            None,
            false,
        ),
        (
            "Adobe Photoshop 2025 Professional Edition",
            "com.adobe.Photoshop",
            "26.1.0",
            3_400_112_233,
            None,
            false,
        ),
        (
            "Affinity Designer 2 Publisher Studio",
            "com.seriflabs.affinitydesigner2",
            "2.5.3",
            1_204_889_001,
            None,
            false,
        ),
        (
            "Android Studio Koala Feature Drop Distribution",
            "com.google.android.studio",
            "2024.1.2.12",
            5_889_120_443,
            None,
            false,
        ),
        (
            "Antigravity",
            "com.devopen.antigravity",
            "2.32.1",
            515_100_455,
            None,
            false,
        ),
        (
            "Blender Foundation Blender Animation Studio",
            "org.blenderfoundation.blender",
            "4.2.1",
            998_112_004,
            Some("blender"),
            false,
        ),
        (
            "Çalışma Alanı Yöneticisi Profesyonel Sürüm",
            "com.devopen.calisma-alani",
            "3.8.14",
            745_221_009,
            None,
            false,
        ),
        (
            "Docker Desktop for Apple Silicon",
            "com.docker.docker",
            "4.34.3",
            2_004_556_712,
            Some("docker"),
            true,
        ),
        (
            "Figma Collaborative Interface Design Tool",
            "com.figma.Desktop",
            "124.6.2",
            612_003_441,
            None,
            false,
        ),
        (
            "Final Cut Pro Creative Post Production",
            "com.apple.FinalCut",
            "10.7.1",
            4_112_889_003,
            None,
            false,
        ),
        (
            "Google Chrome Canary Developer Build",
            "com.google.Chrome.canary",
            "132.0.6789.2",
            1_889_004_112,
            None,
            false,
        ),
        (
            "Görsel Stüdyo İçerik Yönetim Uygulaması",
            "com.devopen.gorsel-studyo",
            "12.0.4",
            1_332_889_540,
            None,
            false,
        ),
        (
            "JetBrains IntelliJ IDEA Ultimate Edition",
            "com.jetbrains.intellij",
            "2024.3.1",
            3_221_887_665,
            None,
            false,
        ),
        (
            "Kapsamlı Ses Düzenleyici Profesyonel Paket",
            "com.devopen.ses-duzenleyici",
            "9.4.0",
            1_744_002_881,
            None,
            false,
        ),
        (
            "LibreOffice Productivity Suite Distribution",
            "org.libreoffice.script",
            "24.8.3",
            1_889_443_210,
            Some("libreoffice"),
            false,
        ),
        (
            "Logic Pro Advanced Music Production Studio",
            "com.apple.logic10",
            "11.0.1",
            2_331_889_004,
            None,
            false,
        ),
        (
            "Microsoft Visual Studio Code Insiders Build",
            "com.microsoft.VSCodeInsiders",
            "1.96.0",
            884_112_339,
            None,
            false,
        ),
        (
            "Müzik Prodüksiyon Merkezi İleri Seviye",
            "com.devopen.muzik-merkezi",
            "5.2.11",
            1_220_889_445,
            None,
            false,
        ),
        (
            "OBS Studio Broadcasting and Recording",
            "com.obsproject.obs-studio",
            "31.0.0",
            745_889_112,
            Some("obs"),
            false,
        ),
        (
            "OrbStack Docker Kubernetes Development",
            "dev.orbstack.OrbStack",
            "1.9.2",
            1_004_889_332,
            None,
            false,
        ),
        (
            "Postman API Development Collaboration Platform",
            "com.postmanlabs.mac",
            "11.22.0",
            1_112_889_770,
            None,
            false,
        ),
        (
            "Ses Kayıt ve Miksleme Konsolu",
            "com.devopen.ses-kayit",
            "3.1.7",
            512_004_889,
            None,
            false,
        ),
        (
            "Slack Team Communication Workspace",
            "com.tinyspeck.slackmacgap",
            "4.41.98",
            889_112_004,
            None,
            false,
        ),
        (
            "Steam Game Distribution Client",
            "com.valvesoftware.steam",
            "4.0.1",
            1_445_889_002,
            None,
            false,
        ),
        (
            "Tasarım Varlık Kütüphanesi Yöneticisi",
            "com.devopen.tasarim-varlik",
            "7.0.9",
            622_889_113,
            None,
            false,
        ),
        (
            "Unity Hub Editor Version Manager",
            "com.unity3d.unityhub",
            "3.9.0",
            498_112_889,
            None,
            false,
        ),
        (
            "Veri Tabanı Modelleme ve Sorgu Aracı",
            "com.devopen.veri-tabani",
            "2.14.3",
            1_881_004_556,
            None,
            false,
        ),
        (
            "Xcode Command Line Developer Tools",
            "com.apple.dt.Xcode",
            "16.1.0",
            6_889_112_445,
            None,
            false,
        ),
    ];

    entries
        .into_iter()
        .enumerate()
        .map(
            |(index, (name, bundle_id, version, bytes, brew_cask, is_running))| {
                let root = if index % 3 == 0 {
                    "/Users/tester/Applications"
                } else {
                    "/Applications"
                };
                InstalledApplication {
                    name: name.to_string(),
                    path: format!("{root}/{name}.app"),
                    bundle_id: bundle_id.to_string(),
                    version: version.to_string(),
                    bytes,
                    brew_cask: brew_cask.map(str::to_string),
                    is_running,
                    ownership: brew_cask
                        .map(|token| AppOwnership::Homebrew {
                            token: token.to_string(),
                        })
                        .unwrap_or(AppOwnership::Unmanaged),
                }
            },
        )
        .collect()
}

pub fn app_components() -> Vec<AppComponent> {
    [
        (
            "Application bundle",
            "/Applications/Antigravity.app",
            480_112_889,
            "safe",
        ),
        (
            "Application Support files",
            "/Users/tester/Library/Application Support/com.devopen.antigravity",
            22_889_112,
            "safe",
        ),
        (
            "Caches",
            "/Users/tester/Library/Caches/com.devopen.antigravity",
            8_112_889,
            "safe",
        ),
        (
            "Saved application state",
            "/Users/tester/Library/Saved Application State/com.devopen.antigravity.savedState",
            1_889_112,
            "safe",
        ),
        (
            "Preferences and session databases",
            "/Users/tester/Library/Preferences/com.devopen.antigravity.plist",
            2_004_112,
            "userData",
        ),
    ]
    .into_iter()
    .map(|(label, path, bytes, risk)| AppComponent {
        label: label.to_string(),
        path: path.to_string(),
        bytes,
        risk: risk.to_string(),
        selected: true,
    })
    .collect()
}

pub fn populated_app_uninstaller_state() -> AppUninstallerViewState {
    let apps = installed_applications();
    let components = app_components();
    let selected_component_paths: HashSet<String> = components
        .iter()
        .filter(|component| !component.risk.contains("userData"))
        .map(|component| component.path.clone())
        .collect();
    AppUninstallerViewState {
        is_loading: false,
        is_loading_components: false,
        apps,
        selected_app_index: Some(4),
        app_components: components,
        selected_component_paths,
        search_query: String::new(),
        icons: Default::default(),
        // Fixture rows behave like the inventory of one completed scan.
        scan_generation: 1,
    }
}

/// Seed deterministic in-memory bundle icons for the fixture applications.
///
/// These are drawn squares, not the artwork of the applications they stand in for: they exist so
/// the texture path can be exercised without reading a single file from disk.
pub fn fixture_app_icons(state: &mut AppUninstallerViewState) {
    for (index, app) in state.apps.iter().enumerate() {
        let pixels = fixture_icon(index as u32);
        state.icons.store(&app.path, Some(pixels));
    }
}

/// Opaque rounded square with a lighter inner disc, matching the 64 px cached texture edge.
fn fixture_icon(seed: u32) -> BundleIconPixels {
    let edge = ICON_TEXTURE_EDGE;
    let radius = edge as f32 * 0.22;
    let hue = (seed as f32 * 0.113) % 1.0;
    let (red, green, blue) = hue_to_rgb(hue);
    let mut rgba = Vec::with_capacity((edge * edge * 4) as usize);
    for y in 0..edge {
        for x in 0..edge {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let corner_x = (radius - fx).max(fx - (edge as f32 - radius)).max(0.0);
            let corner_y = (radius - fy).max(fy - (edge as f32 - radius)).max(0.0);
            let inside = corner_x * corner_x + corner_y * corner_y <= radius * radius;
            if !inside {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let dx = fx - edge as f32 * 0.5;
            let dy = fy - edge as f32 * 0.5;
            let disc = dx * dx + dy * dy <= (edge as f32 * 0.17).powi(2);
            let shade = if disc {
                (red / 2 + 128, green / 2 + 128, blue / 2 + 128)
            } else {
                (red, green, blue)
            };
            rgba.extend_from_slice(&[shade.0, shade.1, shade.2, 255]);
        }
    }
    BundleIconPixels::from_rgba(edge, edge, rgba).expect("fixture icon is RGBA")
}

fn hue_to_rgb(hue: f32) -> (u8, u8, u8) {
    let sector = hue * 6.0;
    let channel = |offset: f32| {
        let value = (sector + offset).rem_euclid(6.0);
        let scaled = (value - 3.0).abs().clamp(1.0, 2.0) - 1.0;
        (scaled * 255.0).clamp(0.0, 255.0) as u8
    };
    (channel(0.0), channel(4.0), channel(2.0))
}

pub fn populated_developer_state() -> DeveloperStorageViewState {
    let sections = [
        (
            "Node package managers and global caches",
            "~/.npm/_cacache and ~/.yarn/berry/cache",
            12_889_112_445,
            true,
        ),
        (
            "Rust build artifacts and cargo registry sources",
            "~/Library/Caches/org.rust-lang.cargo and ~/Projects/uzun-proje-dizini/target",
            8_112_889_004,
            true,
        ),
        (
            "Homebrew download cache",
            "~/Library/Caches/Homebrew",
            4_889_112_339,
            true,
        ),
        (
            "Xcode DerivedData and simulator runtimes",
            "~/Library/Developer/Xcode/DerivedData",
            22_112_889_004,
            false,
        ),
    ];
    DeveloperStorageViewState {
        is_scanning: false,
        has_scanned: true,
        sections: sections
            .into_iter()
            .map(|(name, path, bytes, cleanable)| DeveloperSection {
                name: name.to_string(),
                path: Some(path.to_string()),
                bytes,
                description: "Rebuildable cache".to_string(),
                cleanable,
                action_type: "delete_children".to_string(),
            })
            .collect(),
        runtimes: container_runtimes(),
    }
}

/// One running runtime with a Docker breakdown and one stopped runtime with disk usage only.
pub fn container_runtimes() -> Vec<ContainerRuntime> {
    let usage = |kind, size_bytes, reclaimable_bytes| DockerResourceUsage {
        kind,
        total_count: Some(3),
        active: Some(1),
        size_bytes,
        reclaimable_bytes,
    };
    vec![
        ContainerRuntime {
            kind: RuntimeKind::OrbStack,
            profile: None,
            data_paths: vec![PathBuf::from(
                "~/Library/Group Containers/HUAQ24HBR6.dev.orbstack/data",
            )],
            disk_bytes: 9_663_676_416,
            disk_complete: true,
            state: RuntimeState::Running,
            docker_socket: Some(PathBuf::from("~/.orbstack/run/docker.sock")),
            docker_usage: DockerUsage::Available(vec![
                usage(DockerResourceKind::Images, 4_200_000_000, 1_900_000_000),
                usage(DockerResourceKind::Containers, 120_000_000, 0),
                usage(DockerResourceKind::LocalVolumes, 800_000_000, 300_000_000),
                usage(DockerResourceKind::BuildCache, 2_100_000_000, 2_100_000_000),
            ]),
        },
        ContainerRuntime {
            kind: RuntimeKind::Colima,
            profile: Some("default".into()),
            data_paths: vec![PathBuf::from("~/.colima/_lima/colima")],
            disk_bytes: 5_583_457_484,
            disk_complete: true,
            state: RuntimeState::Stopped,
            docker_socket: Some(PathBuf::from("~/.colima/default/docker.sock")),
            docker_usage: DockerUsage::NotRunning,
        },
    ]
}

pub fn populated_project_purge_state() -> ProjectPurgeViewState {
    let artifacts = [
        (
            "node_modules",
            "/Users/tester/Projects/uzun-proje-dizini/node_modules",
            "uzun-proje-dizini",
            3_112_889_004,
        ),
        (
            "target",
            "/Users/tester/Projects/ikinci-proje/target",
            "ikinci-proje",
            8_889_112_445,
        ),
        (
            ".venv",
            "/Users/tester/Projects/veri-bilimi-calisma-alani/.venv",
            "veri-bilimi-calisma-alani",
            1_889_004_112,
        ),
    ];
    ProjectPurgeViewState {
        search_paths: vec![PathBuf::from("/Users/tester/Projects")],
        selected_paths: HashSet::new(),
        is_scanning: false,
        artifacts: artifacts
            .into_iter()
            .map(|(name, path, project_name, bytes)| ProjectArtifact {
                name: name.to_string(),
                path: path.to_string(),
                project_path: format!("/Users/tester/Projects/{project_name}"),
                project_name: project_name.to_string(),
                bytes,
                artifact_type: "build".to_string(),
            })
            .collect(),
    }
}

pub fn populated_large_files_state() -> LargeFilesViewState {
    let files = [
        (
            "Uzun İsimli Büyük Video Prodüksiyon Arşivi 2025.mov",
            "/Users/tester/Movies/Arsiv/Uzun İsimli Büyük Video Prodüksiyon Arşivi 2025.mov",
            18_889_112_445,
        ),
        (
            "veritabani-yedek-2025-11-18.sql",
            "/Users/tester/Documents/Yedekler/veritabani-yedek-2025-11-18.sql",
            6_112_889_004,
        ),
        (
            "Tasarım Varlık Kütüphanesi Arşivi.psd",
            "/Users/tester/Downloads/Tasarım Varlık Kütüphanesi Arşivi.psd",
            4_889_004_112,
        ),
    ];
    LargeFilesViewState {
        search_paths: vec![PathBuf::from("/Users/tester")],
        min_size_bytes: 500 * 1024 * 1024,
        older_than_days: None,
        selected_paths: HashSet::new(),
        is_scanning: false,
        has_scanned: true,
        files: files
            .into_iter()
            .map(|(name, path, size)| LargeOldFile {
                path: path.to_string(),
                name: name.to_string(),
                size,
                modified: "2025-11-18 08:33:02".to_string(),
                extension: "mov".to_string(),
            })
            .collect(),
    }
}

pub fn populated_duplicates_state() -> DuplicateFinderViewState {
    let groups = (0..4)
        .map(|index| DuplicateGroup {
            hash: format!("fixture-hash-{index}"),
            size: 889_112_004 + index * 1024,
            files: vec![
                format!("/Users/tester/Downloads/uzun-dosya-adi-kopya-{index}.dmg"),
                format!("/Users/tester/Documents/Arsiv/uzun-dosya-adi-kopya-{index}.dmg"),
            ],
        })
        .collect();
    DuplicateFinderViewState {
        search_paths: vec![PathBuf::from("/Users/tester/Downloads")],
        min_size_bytes: 1024 * 1024,
        groups,
        selected_paths: HashSet::new(),
        is_scanning: false,
        has_scanned: true,
    }
}
