//! The Developer Storage view renders the container runtime inventory as information only.

use eframe::egui::{self, epaint, Rect, Vec2};
use macmaid_core::container_runtimes::{
    ContainerRuntime, DockerResourceKind, DockerResourceUsage, DockerUsage, RuntimeKind,
    RuntimeState,
};
use macmaid_core::i18n::{translate, Language};
use macmaid_gui::theme::ThemeMode;
use macmaid_gui::views::developer::{
    docker_usage_text, render_developer_storage_view, runtime_size_text, runtime_title,
    DeveloperStorageAction, DeveloperStorageViewState,
};
use std::path::PathBuf;

/// One running runtime with a Docker breakdown and one stopped Colima profile.
fn fixture_runtimes() -> Vec<ContainerRuntime> {
    let usage = |kind, size_bytes| DockerResourceUsage {
        kind,
        total_count: Some(2),
        active: Some(1),
        size_bytes,
        reclaimable_bytes: size_bytes / 2,
    };
    vec![
        ContainerRuntime {
            kind: RuntimeKind::OrbStack,
            profile: None,
            data_paths: vec![PathBuf::from("/fixture/orbstack")],
            disk_bytes: 9_000_000_000,
            disk_complete: true,
            state: RuntimeState::Running,
            docker_socket: Some(PathBuf::from("/fixture/orbstack/docker.sock")),
            docker_usage: DockerUsage::Available(vec![
                usage(DockerResourceKind::Images, 4_000_000_000),
                usage(DockerResourceKind::Containers, 100_000_000),
                usage(DockerResourceKind::LocalVolumes, 800_000_000),
                usage(DockerResourceKind::BuildCache, 2_000_000_000),
            ]),
        },
        ContainerRuntime {
            kind: RuntimeKind::Colima,
            profile: Some("default".into()),
            data_paths: vec![PathBuf::from("/fixture/colima")],
            disk_bytes: 5_500_000_000,
            disk_complete: true,
            state: RuntimeState::Stopped,
            docker_socket: Some(PathBuf::from("/fixture/colima/docker.sock")),
            docker_usage: DockerUsage::NotRunning,
        },
    ]
}

fn flatten<'a>(shape: &'a epaint::Shape, out: &mut Vec<&'a epaint::Shape>) {
    match shape {
        epaint::Shape::Vec(shapes) => shapes.iter().for_each(|shape| flatten(shape, out)),
        other => out.push(other),
    }
}

fn painted(output: &egui::FullOutput) -> Vec<String> {
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        let mut shapes = Vec::new();
        flatten(&clipped.shape, &mut shapes);
        for shape in shapes {
            if let epaint::Shape::Text(text) = shape {
                texts.push(text.galley.text().to_owned());
            }
        }
    }
    texts
}

fn render(
    state: &mut DeveloperStorageViewState,
    language: Language,
) -> (Vec<String>, DeveloperStorageAction) {
    let context = egui::Context::default();
    let theme = ThemeMode::Light;
    let mut action = DeveloperStorageAction::None;
    let mut output = None;
    // Two frames so layout settles before the painted text is inspected.
    for _ in 0..2 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1180.0, 1600.0),
            )),
            ..Default::default()
        };
        output = Some(context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                action = render_developer_storage_view(ui, &theme, state, None, language);
            });
        }));
    }
    (painted(&output.expect("frame")), action)
}

#[test]
fn runtimes_are_shown_even_when_no_developer_cache_exists() {
    for language in [Language::English, Language::Turkish] {
        let mut state = DeveloperStorageViewState {
            has_scanned: true,
            runtimes: fixture_runtimes(),
            ..DeveloperStorageViewState::default()
        };
        let (texts, action) = render(&mut state, language);
        let contains = |needle: &str| texts.iter().any(|text| text.contains(needle));

        assert!(contains(translate("Container Runtimes", language)));
        assert!(contains(&runtime_title(&state.runtimes[1], language)));
        assert!(contains(translate("Running", language)));
        assert!(contains(translate("Stopped", language)));
        assert!(contains(translate(
            "Docker engine is not running; showing disk usage only.",
            language
        )));
        assert!(contains(translate("Images", language)));
        assert!(
            !contains(translate("No developer caches found.", language)),
            "the empty state must not hide detected runtimes"
        );
        assert!(
            !contains(translate("Clean", language)),
            "runtime cards must never offer a cleanup action"
        );
        assert!(matches!(action, DeveloperStorageAction::None));
    }
}

#[test]
fn every_docker_usage_state_has_a_turkish_line() {
    let states = [
        DockerUsage::NotRunning,
        DockerUsage::CliMissing,
        DockerUsage::Unreadable,
    ];
    for usage in &states {
        let english = docker_usage_text(usage, Language::English);
        let turkish = docker_usage_text(usage, Language::Turkish);
        assert!(!english.is_empty());
        assert_ne!(english, turkish, "{usage:?} must be translated");
    }
    let running = &fixture_runtimes()[0].docker_usage;
    let turkish = docker_usage_text(running, Language::Turkish);
    for label in [
        "İmajlar",
        "Konteynerler",
        "Yerel Birimler",
        "Derleme Önbelleği",
    ] {
        assert!(turkish.contains(label), "{turkish}");
    }
    assert!(!turkish.contains("Images") && !turkish.contains("reclaimable"));
}

#[test]
fn unattached_lima_disks_and_incomplete_sizes_are_labelled() {
    let mut runtime = fixture_runtimes().remove(1);
    runtime.kind = RuntimeKind::Lima;
    runtime.profile = None;
    runtime.docker_socket = None;
    for language in [Language::English, Language::Turkish] {
        let title = runtime_title(&runtime, language);
        assert!(
            title.contains(translate("Unattached disks", language)),
            "{title}"
        );
    }
    assert_eq!(
        translate("Unattached disks", Language::Turkish),
        "Bağlı olmayan diskler"
    );

    assert!(!runtime_size_text(&runtime).starts_with('≥'));
    runtime.disk_complete = false;
    assert!(runtime_size_text(&runtime).starts_with("≥ "));
}
