use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn workspace_version() -> String {
    let manifest = fs::read_to_string(root().join("Cargo.toml")).expect("Cargo.toml");
    manifest
        .lines()
        .find_map(|line| {
            let line = line.trim();
            line.strip_prefix("version = \"")
                .and_then(|value| value.strip_suffix('"'))
        })
        .expect("workspace version")
        .to_string()
}

#[test]
fn cargo_lock_matches_workspace_version() {
    let version = workspace_version();
    let lock = fs::read_to_string(root().join("Cargo.lock")).expect("Cargo.lock");
    let gui_section = lock
        .split("[[package]]")
        .find(|section| section.contains("name = \"macmaid-gui\""))
        .expect("macmaid-gui package in lockfile");
    assert!(
        gui_section.contains(&format!("version = \"{version}\"")),
        "Cargo.lock version must match Cargo.toml"
    );
}

#[test]
fn app_bundle_build_does_not_package_a_cli() {
    let script =
        fs::read_to_string(root().join("scripts/build-macos-app.sh")).expect("build script");
    assert!(script.contains("cargo build --release -p macmaid-gui"));
    assert!(!script.contains("target/release/macmaid\""));
    assert!(!root().join("crates/macmaid-cli").exists());
    assert!(!root().join("crates/macmaid-tui").exists());
    assert!(!root().join("src/macmaid").exists());
}

#[test]
fn release_workflow_publishes_only_desktop_artifacts() {
    let workflow =
        fs::read_to_string(root().join(".github/workflows/macos-dmg.yml")).expect("workflow");
    assert!(workflow.contains("MacMaid-$VERSION-$BUILD_ARCH.dmg"));
    assert!(!workflow.contains("CLI_TARBALL"));
    assert!(!workflow.contains("Formula/macmaid.rb <<"));
}
