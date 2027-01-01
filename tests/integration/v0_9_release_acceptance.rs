//! Acceptance tests for the VELO `v0.9.0` release: bilingual docs, changelog and registry.

use std::fs;
use std::path::Path;

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed reading {rel}: {e}"))
}

#[test]
fn v0_9_docs_changelog_and_registry_are_published() {
    for rel in [
        "README.md",
        "README.es.md",
        "CHANGELOG.md",
        "CHANGELOG.es.md",
    ] {
        let text = read(rel);
        assert!(text.contains("`v0.9.0`"), "{rel} missing v0.9.0");
        assert!(
            text.contains("VELO-SPEC-044"),
            "{rel} missing VELO-SPEC-044"
        );
    }
    for rel in ["CHANGELOG.md", "CHANGELOG.es.md"] {
        assert!(
            read(rel).contains("\n## `v0.9.0`\n"),
            "{rel} still marks v0.9.0 as unreleased"
        );
    }
    let row = "| `VELO-SPEC-044` | 0.9.0 |";
    assert!(
        read("SPECIFICATIONS/REGISTRY.md").contains(row),
        "REGISTRY.md missing {row}"
    );
}
