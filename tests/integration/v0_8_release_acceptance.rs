//! Acceptance tests for the VELO `v0.8.0` release: published version, bilingual docs, and the
//! contract between the installer and the packages (`VELO-SPEC-040`).

use std::fs;
use std::path::Path;

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed reading {rel}: {e}"))
}

#[test]
fn v0_8_docs_changelog_and_registry_are_published() {
    for rel in [
        "README.md",
        "README.es.md",
        "CHANGELOG.md",
        "CHANGELOG.es.md",
    ] {
        let text = read(rel);
        assert!(text.contains("`v0.8.0`"), "{rel} missing v0.8.0");
        assert!(text.contains("VELO-SPEC-040"), "{rel} missing VELO-SPEC-040");
    }
    let row = "| `VELO-SPEC-040` | 0.8.0 |";
    assert!(
        read("SPECIFICATIONS/REGISTRY.md").contains(row),
        "REGISTRY.md missing {row}"
    );
}

#[test]
fn installer_and_package_script_agree_on_the_package_contents() {
    let install = read("install.sh");
    let package = read("tools/release/package.sh");
    let workflow = read(".github/workflows/release.yml");

    let files = install
        .lines()
        .find_map(|l| l.trim().strip_prefix("for file in ")?.strip_suffix("; do"))
        .expect("install.sh lists the package files");
    assert!(files.ends_with("bin/velo"), "`velo` must be installed last");
    for file in files.split(' ') {
        let dir = file.rsplit_once('/').unwrap().0;
        assert!(package.contains(&format!("$root/{dir}")), "{file}");
        for readme in ["README.md", "README.es.md"] {
            let uninstall = read(readme);
            let uninstall = uninstall
                .lines()
                .find(|l| l.contains("(cd ~/.velo && rm "))
                .expect("uninstall command");
            assert!(uninstall.contains(file), "{readme} does not remove {file}");
        }
    }

    for target in [
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "aarch64-unknown-linux-gnu",
        "x86_64-unknown-linux-gnu",
    ] {
        assert!(package.contains(&format!("{target})")), "{target}");
        assert!(workflow.contains(&format!("target: {target},")), "{target}");
    }
}
