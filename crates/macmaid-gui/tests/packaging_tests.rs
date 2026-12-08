use std::fs;
use std::path::PathBuf;
use std::process::Command;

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

fn position(haystack: &str, needle: &str, what: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("{what}: `{needle}` not found"))
}

#[test]
fn release_dmg_is_universal_and_the_tap_downloads_that_asset() {
    let workflow =
        fs::read_to_string(root().join(".github/workflows/macos-dmg.yml")).expect("workflow");
    // The DMG job builds the universal asset and the tap job downloads the same name.
    assert!(workflow.contains("BUILD_ARCH: universal"));
    assert!(workflow.contains("targets: aarch64-apple-darwin, x86_64-apple-darwin"));
    assert!(workflow.contains("DMG=\"MacMaid-$VERSION-universal.dmg\""));
    assert!(!workflow.contains("arm64.dmg"));
    assert!(!workflow.contains("BUILD_ARCH: arm64"));
    // The cask comes from the shared generator, never an inline heredoc.
    assert!(workflow.contains("./scripts/generate-homebrew-cask.sh"));
    assert!(!workflow.contains("cask \"macmaid\" do"));
    assert!(!workflow.contains("depends_on arch"));

    let generator =
        fs::read_to_string(root().join("scripts/generate-homebrew-cask.sh")).expect("generator");
    assert!(generator.contains("MacMaid-#{version}-universal.dmg"));
}

#[test]
fn tap_is_validated_before_it_is_pushed() {
    let workflow =
        fs::read_to_string(root().join(".github/workflows/macos-dmg.yml")).expect("workflow");
    let tap_job = &workflow[position(&workflow, "update-homebrew-tap:", "tap job")..];
    assert!(
        tap_job.contains("runs-on: macos-15"),
        "Homebrew validation needs a macOS runner"
    );
    let generate = position(tap_job, "generate-homebrew-cask.sh", "tap job");
    let validate = position(tap_job, "./scripts/validate-homebrew-tap.sh tap", "tap job");
    let push = position(tap_job, "git -C tap push", "tap job");
    assert!(generate < validate, "the generated cask must be validated");
    assert!(validate < push, "the tap must be validated before the push");

    // The full tap, as it would be pushed, is validated before a release or tag exists.
    let build_job = &workflow[position(&workflow, "build-dmg:", "build job")
        ..position(&workflow, "  release:", "release job")];
    let clone = position(
        build_job,
        "git clone --depth 1 \"https://github.com/${TAP_REPOSITORY}.git\" \"$PREVIEW\"",
        "build job",
    );
    let generate = position(
        build_job,
        "./scripts/generate-homebrew-cask.sh",
        "build job",
    );
    let retire = position(
        build_job,
        "rm -f \"$PREVIEW/Formula/macmaid.rb\"",
        "build job",
    );
    let validate = position(
        build_job,
        "./scripts/validate-homebrew-tap.sh \"$PREVIEW\"",
        "build job",
    );
    assert!(clone < generate && generate < retire && retire < validate);
    let release_job = &workflow[position(&workflow, "  release:", "release job")
        ..position(&workflow, "update-homebrew-tap:", "tap job")];
    assert!(
        release_job.contains("needs: build-dmg"),
        "the release and its tag must wait for the tap preview validation"
    );

    let validator =
        fs::read_to_string(root().join("scripts/validate-homebrew-tap.sh")).expect("validator");
    assert!(validator.contains("brew readall --os=all --arch=all"));
    assert!(validator.contains("brew style"));
    assert!(validator.contains("brew audit --os=all --arch=all"));
    // readall skips untrusted taps with exit 0; trust must be granted in an isolated config and
    // a known-invalid control tap must be rejected first.
    assert!(validator.contains("brew trust --tap"));
    assert!(validator.contains("XDG_CONFIG_HOME=\"$WORK/config\""));
    assert!(validator.contains("depends_on macos: \">= :ventura\""));
    assert!(validator.contains("Negative control loaded cleanly"));
}

#[test]
fn releasing_requires_a_dispatch_from_main_and_a_write_capable_release_job_only() {
    let workflow =
        fs::read_to_string(root().join(".github/workflows/macos-dmg.yml")).expect("workflow");
    let release = position(&workflow, "  release:", "release job");
    let tap = position(&workflow, "update-homebrew-tap:", "tap job");

    // Verification and build jobs must not hold a write-capable token.
    let before_release = &workflow[..release];
    assert!(before_release.contains("permissions:\n  contents: read"));
    assert!(!before_release.contains("contents: write"));

    // A tag may only be created for a commit on main, and the publishing job is the only one
    // that receives write access.
    let release_job = &workflow[release..tap];
    assert!(release_job.contains("github.ref == 'refs/heads/main'"));
    assert!(release_job.contains("permissions:\n      contents: write"));
    assert!(release_job.contains("needs: build-dmg"));
}

#[test]
fn quality_gate_runs_the_sandboxed_suite_and_the_declared_minimum() {
    let workflow = fs::read_to_string(root().join(".github/workflows/ci.yml")).expect("workflow");
    assert!(workflow.contains("./scripts/test-sandboxed.sh"));
    assert!(workflow.contains("dtolnay/rust-toolchain@1.88.0"));
    assert!(workflow.contains("cargo check --workspace --all-targets --locked"));
    assert!(workflow.contains("BUILD_ARCH=universal ./scripts/build-macos-app.sh"));
    assert!(workflow.contains("lipo \"$EXE\" -verify_arch arm64"));
    assert!(workflow.contains("lipo \"$EXE\" -verify_arch x86_64"));

    let release =
        fs::read_to_string(root().join(".github/workflows/macos-dmg.yml")).expect("workflow");
    assert!(release.contains("./scripts/test-sandboxed.sh"));
}

fn generate_cask(args: &[&str]) -> std::process::Output {
    Command::new("sh")
        .arg(root().join("scripts/generate-homebrew-cask.sh"))
        .args(args)
        .output()
        .expect("run cask generator")
}

#[test]
fn generated_cask_supports_intel_and_apple_silicon_on_ventura() {
    let sha = "6a31fe98ebf0cc5c6f00459383d1844287001441f4f3bcd020ce14dca3f30bd6";
    let output = generate_cask(&["1.2.3", sha, "DevOpen-io/MacMaid"]);
    assert!(output.status.success(), "{output:?}");
    let cask = String::from_utf8(output.stdout).expect("utf-8 cask");
    assert!(cask.starts_with("cask \"macmaid\" do\n"));
    assert!(cask.contains("version \"1.2.3\""));
    assert!(cask.contains(&format!("sha256 \"{sha}\"")));
    assert!(cask.contains(
        "url \"https://github.com/DevOpen-io/MacMaid/releases/download/v#{version}/MacMaid-#{version}-universal.dmg\""
    ));
    assert!(cask.contains("depends_on macos: :ventura"));
    assert!(!cask.contains("depends_on arch"));
    assert!(!cask.contains(">= :"));
    assert!(cask.contains("app \"MacMaid.app\""));
}

#[test]
fn cask_generator_rejects_malformed_release_inputs() {
    let sha = "6a31fe98ebf0cc5c6f00459383d1844287001441f4f3bcd020ce14dca3f30bd6";
    let multiline_sha = format!("{sha}\nsystem \"x\"");
    for args in [
        vec!["1.2", sha, "DevOpen-io/MacMaid"],
        vec!["1.2.3", "not-a-sha", "DevOpen-io/MacMaid"],
        vec!["1.2.3", &sha[1..], "DevOpen-io/MacMaid"],
        vec!["1.2.3", sha, "DevOpen-io"],
        vec!["1.2.3", sha, "DevOpen-io/MacMaid\"; system \"x"],
        vec!["1.2.3", sha],
        vec!["1.2.3\nsystem \"x\"", sha, "DevOpen-io/MacMaid"],
        vec!["1.2.3", &multiline_sha, "DevOpen-io/MacMaid"],
        vec!["1.2.3", sha, "DevOpen-io/MacMaid\nsystem \"x\""],
    ] {
        let output = generate_cask(&args);
        assert!(!output.status.success(), "accepted {args:?}");
        assert!(output.stdout.is_empty(), "printed a cask for {args:?}");
    }
}

#[test]
fn app_bundle_build_can_produce_a_universal_ventura_executable() {
    let script =
        fs::read_to_string(root().join("scripts/build-macos-app.sh")).expect("build script");
    assert!(script.contains("BUILD_ARCH=${BUILD_ARCH:-native}"));
    assert!(script.contains("aarch64-apple-darwin"));
    assert!(script.contains("x86_64-apple-darwin"));
    // rustc only honours the deployment target through the environment.
    assert!(script.contains("MACOSX_DEPLOYMENT_TARGET=$MACOS_DEPLOYMENT_TARGET"));
    assert!(script.contains("export MACOSX_DEPLOYMENT_TARGET"));
    assert!(script.contains("<string>${MACOS_DEPLOYMENT_TARGET}</string>"));
    // Slices are merged and stripped before signing; signing last keeps the signature valid.
    let lipo = position(&script, "lipo -create", "build script");
    let strip = position(&script, "strip \"$APP_MACOS/$APP_NAME\"", "build script");
    let verify = position(&script, "verify_executable \"$APP_MACOS", "build script");
    let sign = position(&script, "codesign --force", "build script");
    assert!(lipo < strip && strip < verify && verify < sign);
    assert!(script.contains("codesign --verify --strict"));
    assert!(!script.contains("Ad-hoc codesign failed; continuing"));
}
