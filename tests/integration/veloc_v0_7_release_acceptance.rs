//! Acceptance Tests for M34 (`VELO-SPEC-037` — VELO `v0.7.0` Release & Self-Hosting Bootstrap):
//! - `AT-41a`: `v0.7.0` release metadata (`velo --version`, `velo doctor`, `veloc/velo.toml`)
//!   with additive ABI `v0.4.0` (`0x00000400`) preserved.
//! - `AT-41b`: Three-way fixed point — `veloc1 -> veloc2 -> veloc3` under WASM/WASI plus the
//!   LLVM Native `veloc` build all emit bit-for-bit identical `.wasm` for `veloc/src/main.velo`.
//! - `AT-41c`: `velo fmt --check veloc/src` and `veloc check` with 0 errors / 0 warnings
//!   across all 16 `veloc/src/*.velo` modules.
//! - `AT-41d`: `VELO-SPEC-037` `VERIFIED`, `Benchmark 6` in bilingual `RESULTS`, published
//!   `v0.7.0` CHANGELOG/README/docs/SECURITY/REGISTRY, and zero-username hygiene.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use velo_driver::{RunCapabilities, run_native_with_caps, run_wasm_with_caps};

const RELEASE: &str = "0.7.0";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn velo_bin() -> PathBuf {
    let dbg = repo_root().join("target/debug/velo");
    if dbg.exists() {
        dbg
    } else {
        repo_root().join("target/release/velo")
    }
}

fn scratch(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("velo_m34_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    base
}

fn stage0_build(args: &[&str]) {
    let out = Command::new(velo_bin())
        .args(args)
        .output()
        .expect("velo build");
    assert!(
        out.status.success(),
        "Stage 0 `velo {}` failed:\nstdout={}\nstderr={}",
        args.join(" "),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `veloc` reads its argv through `std::env::args()` (`effects [env.read]`), so the
/// env capability must be granted explicitly; Default Deny otherwise yields an empty
/// argv and `veloc` falls back to `self-check`.
fn caps(allow: &[PathBuf], args: &[&str]) -> RunCapabilities {
    RunCapabilities {
        allow_fs: allow.to_vec(),
        env_vars: vec![("VELOC_TEST".to_string(), "1".to_string())],
        program_args: args.iter().map(|s| s.to_string()).collect(),
        ..RunCapabilities::default()
    }
}

/// Runs `veloc build <main.velo> -o <out>` with the given compiler binary and returns its JSON.
fn veloc_self_build(compiler: &Path, native: bool, out: &Path, allow: &[PathBuf]) -> String {
    let entry = repo_root().join("veloc/src/main.velo");
    let c = caps(
        allow,
        &[
            "build",
            entry.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    let res = if native {
        run_native_with_caps(compiler, &c).expect("run veloc native")
    } else {
        run_wasm_with_caps(compiler, &c).expect("run veloc wasm")
    };
    let json = String::from_utf8_lossy(&res.stdout).into_owned();
    assert_eq!(
        res.status.code(),
        Some(0),
        "veloc self-build with {} failed: {json}\nstderr={}",
        compiler.display(),
        String::from_utf8_lossy(&res.stderr)
    );
    json
}

#[test]
fn at_41a_v0_7_release_metadata_and_abi_preservation() {
    assert_eq!(
        env!("CARGO_PKG_VERSION"),
        RELEASE,
        "workspace version must be {RELEASE}"
    );
    let bin = velo_bin();

    let ver = Command::new(&bin).arg("--version").output().unwrap();
    assert!(ver.status.success());
    let ver_s = String::from_utf8_lossy(&ver.stdout);
    assert!(
        ver_s.contains(&format!("velo {RELEASE}")),
        "unexpected --version: {ver_s}"
    );
    assert!(
        ver_s.contains("ABI v0.4.0") && ver_s.contains("0x00000400"),
        "expected preserved additive ABI v0.4.0: {ver_s}"
    );

    let doc = Command::new(&bin).arg("doctor").output().unwrap();
    assert!(doc.status.success());
    let doc_s = String::from_utf8_lossy(&doc.stdout);
    assert!(
        doc_s.contains(&format!("velo {RELEASE}")),
        "unexpected doctor: {doc_s}"
    );
    assert!(doc_s.contains("v0.4.0 (0x00000400)"), "{doc_s}");

    let manifest = fs::read_to_string(repo_root().join("veloc/velo.toml")).unwrap();
    assert!(
        manifest.contains(&format!("version = \"{RELEASE}\"")),
        "veloc/velo.toml must declare {RELEASE}: {manifest}"
    );
}

#[test]
fn at_41b_three_way_fixed_point_self_hosting_bootstrap() {
    let root = repo_root();
    let base = scratch("at41b");
    let allow = vec![root.clone(), base.clone()];
    let entry = root.join("veloc/src/main.velo");

    let veloc1 = base.join("veloc1.wasm");
    let veloc_native = base.join("veloc_native");
    stage0_build(&[
        "build",
        entry.to_str().unwrap(),
        "-o",
        veloc1.to_str().unwrap(),
    ]);
    stage0_build(&[
        "build",
        "--target",
        "native",
        entry.to_str().unwrap(),
        "-o",
        veloc_native.to_str().unwrap(),
    ]);

    let veloc2 = base.join("veloc2.wasm");
    let veloc3 = base.join("veloc3.wasm");
    let veloc_n = base.join("veloc_n.wasm");

    let j2 = veloc_self_build(&veloc1, false, &veloc2, &allow);
    assert!(j2.contains("\"ok\":true"), "{j2}");
    assert!(j2.contains("\"ir_verified\":true"), "{j2}");
    let j3 = veloc_self_build(&veloc2, false, &veloc3, &allow);
    assert!(j3.contains("\"ok\":true"), "{j3}");
    let jn = veloc_self_build(&veloc_native, true, &veloc_n, &allow);
    assert!(jn.contains("\"ok\":true"), "{jn}");

    let b2 = fs::read(&veloc2).unwrap();
    let b3 = fs::read(&veloc3).unwrap();
    let bn = fs::read(&veloc_n).unwrap();
    assert!(
        !b2.is_empty() && b2.starts_with(b"\0asm"),
        "veloc2.wasm is not a WASM module"
    );
    assert!(b2 == b3, "fixed point broken: veloc2.wasm != veloc3.wasm");
    assert!(
        b2 == bn,
        "backend divergence: veloc2.wasm != LLVM Native veloc output"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_41c_veloc_sources_fmt_and_self_check_all_modules() {
    let root = repo_root();
    let bin = velo_bin();

    let fmt_out = Command::new(&bin)
        .args(["fmt", "--check", root.join("veloc/src").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        fmt_out.status.success(),
        "fmt check failed:\n{}",
        String::from_utf8_lossy(&fmt_out.stderr)
    );

    let base = scratch("at41c");
    let veloc_native = base.join("veloc_native");
    let entry = root.join("veloc/src/main.velo");
    stage0_build(&[
        "build",
        "--target",
        "native",
        entry.to_str().unwrap(),
        "-o",
        veloc_native.to_str().unwrap(),
    ]);

    let mut modules: Vec<PathBuf> = fs::read_dir(root.join("veloc/src"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "velo"))
        .collect();
    modules.sort();
    // v0.7.0 shipped 16 modules; later milestones may add more (M35 adds `ownership.velo`).
    assert!(
        modules.len() >= 16,
        "expected at least 16 veloc modules, found {modules:?}"
    );

    for m in &modules {
        let c = caps(std::slice::from_ref(&root), &["check", m.to_str().unwrap()]);
        let res = run_native_with_caps(&veloc_native, &c).expect("run veloc check");
        let json = String::from_utf8_lossy(&res.stdout);
        let rel = m.strip_prefix(&root).unwrap().display();
        assert_eq!(
            res.status.code(),
            Some(0),
            "veloc check failed on {rel}: {json}"
        );
        assert!(json.contains("\"ok\":true"), "{rel}: {json}");
        assert!(json.contains("\"error_count\":0"), "{rel}: {json}");
        assert!(json.contains("\"warning_count\":0"), "{rel}: {json}");
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_41d_v0_7_benchmarks_docs_spec_and_registry() {
    let root = repo_root();

    let spec =
        fs::read_to_string(root.join(
            "SPECIFICATIONS/COMPILER/VELO-SPEC-037-v0-7-release-and-self-hosting-bootstrap.md",
        ))
        .expect("VELO-SPEC-037 must exist");
    assert!(
        spec.contains("`VERIFIED`"),
        "VELO-SPEC-037 must be VERIFIED"
    );

    for bench_doc in ["benchmarks/RESULTS.md", "benchmarks/RESULTS.es.md"] {
        let content = fs::read_to_string(root.join(bench_doc)).unwrap();
        assert!(content.contains("v0.7.0"), "{bench_doc} missing v0.7.0");
        assert!(
            content.contains("Benchmark 6"),
            "{bench_doc} missing Benchmark 6"
        );
        assert!(
            content.contains("veloc3.wasm"),
            "{bench_doc} missing fixed-point evidence"
        );
    }
    let runner = fs::read_to_string(root.join("benchmarks/run_benchmarks.py")).unwrap();
    assert!(
        runner.contains("Benchmark 6"),
        "run_benchmarks.py missing Benchmark 6"
    );

    let doc_checks = [
        ("README.md", &["v0.7.0", "VELO-SPEC-037"][..]),
        ("README.es.md", &["v0.7.0", "VELO-SPEC-037"][..]),
        ("docs/GETTING_STARTED.md", &["v0.7.0"][..]),
        ("docs/GETTING_STARTED.es.md", &["v0.7.0"][..]),
        ("docs/LANGUAGE_TOUR.md", &["v0.7.0"][..]),
        ("docs/LANGUAGE_TOUR.es.md", &["v0.7.0"][..]),
        ("SECURITY.md", &["v0.7.0"][..]),
        ("SECURITY.es.md", &["v0.7.0"][..]),
        ("CHANGELOG.md", &["`v0.7.0`", "VELO-SPEC-037"][..]),
        ("CHANGELOG.es.md", &["`v0.7.0`", "VELO-SPEC-037"][..]),
        (
            "SPECIFICATIONS/REGISTRY.md",
            &["VELO-SPEC-037", "v0.7.0"][..],
        ),
    ];
    for (rel, needles) in doc_checks {
        let text = fs::read_to_string(root.join(rel))
            .unwrap_or_else(|e| panic!("failed reading {rel}: {e}"));
        for needle in needles {
            assert!(
                text.contains(needle),
                "{rel} missing expected string `{needle}`"
            );
        }
        assert!(
            !text.contains("v0.7.0-dev"),
            "{rel} still marks v0.7.0 as in-progress (`v0.7.0-dev`)"
        );
    }

    let forbidden_lower = ["d", "a", "v", "i", "m", "u", "r", "i", "l", "l", "o"].concat();
    let scan_paths = [
        "README.md",
        "README.es.md",
        "CHANGELOG.md",
        "CHANGELOG.es.md",
        "benchmarks/RESULTS.md",
        "benchmarks/RESULTS.es.md",
        "benchmarks/run_benchmarks.py",
        "SPECIFICATIONS/REGISTRY.md",
        "SPECIFICATIONS/COMPILER/VELO-SPEC-037-v0-7-release-and-self-hosting-bootstrap.md",
    ];
    for rel in scan_paths {
        let text = fs::read_to_string(root.join(rel)).unwrap().to_lowercase();
        let text = velo_acceptance_tests::without_install_url(&text);
        assert!(
            !text.contains(&forbidden_lower),
            "privacy violation in {rel}"
        );
    }
}
