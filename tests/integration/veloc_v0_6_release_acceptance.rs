//! Acceptance Tests for M29 (`VELO-SPEC-032` — `veloc` Stage 1 Part 2 Checker & VELO `v0.6.0` Release):
//! - `AT-36a`: Multi-file `veloc check` self-checking across ALL 8 `veloc/src/*.velo` modules,
//!   flagship repo examples (`decimal_exact`, `pqc_financial_vault`, `property_testing_financial`,
//!   `systems_arena_and_crypto`), and `benchmarks/veloc_self_parse/bench_sample.velo`,
//!   verifying 0 errors and bit-for-bit identical RFC 8259 JSON between WASM/WASI and LLVM Native.
//! - `AT-36b`: Negative Semantic, Exact-Decimal, Mutability & Default-Deny Effect Enforcement (`E0201`,
//!   `E0301`, `E0302`, `E0303`, `E0305`, `E0306`, `E0401`, `E0501`, `W0101` + `--deny unused-result`)
//!   verified identically across WASM/WASI and LLVM Native.
//! - `AT-36c`: `v0.6.0` Release Toolchain, additive ABI `v0.4.0` (`0x00000400`) preservation, `velo fmt --check`,
//!   `velo test veloc/src/main.velo`, and `velo doc veloc/src/checker.velo`.
//! - `AT-36d`: Reproducible `v0.6.0` Benchmark Suite (`Benchmark 5a/5b`), `VELO-SPEC-032` `VERIFIED` state,
//!   bilingual EN/ES release documentation consistency, and zero-username hygiene.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use velo_driver::{RunCapabilities, run_native_with_caps, run_wasm_with_caps};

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

fn build_veloc_pair(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("velo_m29_{tag}_{}", std::process::id()));
    let _ = fs::create_dir_all(&base);
    let wasm_out = base.join("veloc.wasm");
    let native_out = base.join("veloc_native");
    let entry = repo_root().join("veloc/src/main.velo");

    let bw = Command::new(velo_bin())
        .args([
            "build",
            entry.to_str().unwrap(),
            "-o",
            wasm_out.to_str().unwrap(),
        ])
        .output()
        .expect("build veloc.wasm");
    assert!(
        bw.status.success(),
        "failed to build veloc.wasm:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&bw.stdout),
        String::from_utf8_lossy(&bw.stderr)
    );

    let bn = Command::new(velo_bin())
        .args([
            "build",
            "--target",
            "native",
            entry.to_str().unwrap(),
            "-o",
            native_out.to_str().unwrap(),
        ])
        .output()
        .expect("build veloc_native");
    assert!(
        bn.status.success(),
        "failed to build veloc_native:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&bn.stdout),
        String::from_utf8_lossy(&bn.stderr)
    );

    (wasm_out, native_out)
}

fn run_veloc_both(
    wasm_bin: &Path,
    native_bin: &Path,
    allow_dirs: &[PathBuf],
    cli_args: &[&str],
) -> (i32, String) {
    let caps = RunCapabilities {
        allow_fs: allow_dirs.to_vec(),
        env_vars: vec![("VELOC_TEST".to_string(), "1".to_string())],
        program_args: cli_args.iter().map(|s| s.to_string()).collect(),
        ..RunCapabilities::default()
    };

    let w = run_wasm_with_caps(wasm_bin, &caps).expect("run veloc.wasm");
    let n = run_native_with_caps(native_bin, &caps).expect("run veloc_native");
    let wc = w.status.code().unwrap_or(-1);
    let nc = n.status.code().unwrap_or(-1);
    let ws = String::from_utf8_lossy(&w.stdout).into_owned();
    let ns = String::from_utf8_lossy(&n.stdout).into_owned();
    let we = String::from_utf8_lossy(&w.stderr);
    let ne = String::from_utf8_lossy(&n.stderr);
    assert_eq!(
        wc, nc,
        "exit code mismatch WASM ({wc}) vs Native ({nc}) for args {cli_args:?}\nWASM stdout: {ws}\nNative stdout: {ns}\nWASM stderr: {we}\nNative stderr: {ne}"
    );
    assert_eq!(
        ws, ns,
        "stdout JSON mismatch between WASM and Native for args {cli_args:?}"
    );
    (wc, ws)
}

#[test]
fn at_36a_veloc_self_check_multi_file_modules_and_flagship_examples() {
    let (wasm_bin, native_bin) = build_veloc_pair("at36a");
    let root = repo_root();

    // 1. Built-in self-check suite executes cleanly with identical output
    let (sc_code, sc_json) = run_veloc_both(&wasm_bin, &native_bin, &[], &["self-check"]);
    assert_eq!(sc_code, 0, "self-check failed: {sc_json}");
    assert!(sc_json.contains("\"ok\":true"), "{sc_json}");
    assert!(sc_json.contains("\"W0101\""), "{sc_json}");

    // 2. Self-checking ALL 8 modules of `veloc/src/` with transitive local dep resolution
    let veloc_modules = [
        "veloc/src/span.velo",
        "veloc/src/diag.velo",
        "veloc/src/token.velo",
        "veloc/src/lexer.velo",
        "veloc/src/ast.velo",
        "veloc/src/parser.velo",
        "veloc/src/checker.velo",
        "veloc/src/main.velo",
    ];
    for rel in veloc_modules {
        let abs = root.join(rel);
        let (code, json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&root),
            &["check", abs.to_str().unwrap()],
        );
        assert_eq!(code, 0, "veloc check failed on {rel}: {json}");
        assert!(json.contains("\"ok\":true"), "{rel}: {json}");
        assert!(json.contains("\"error_count\":0"), "{rel}: {json}");
        assert!(json.contains("\"warning_count\":0"), "{rel}: {json}");
    }

    // 3. Flagship repo examples + Benchmark 5 fixture pass `veloc check` identically on both backends
    let examples = [
        ("examples/decimal_exact.velo", true, None),
        ("examples/pqc_financial_vault.velo", true, None),
        ("examples/property_testing_financial.velo", true, None),
        (
            "examples/systems_arena_and_crypto.velo",
            false,
            Some("systems"),
        ),
        ("benchmarks/veloc_self_parse/bench_sample.velo", true, None),
    ];
    for (rel, expects_decimals, lang_profile) in examples {
        let abs = root.join(rel);
        let mut args = vec!["check"];
        if let Some(p) = lang_profile {
            args.push("--profile");
            args.push(p);
        }
        args.push(abs.to_str().unwrap());
        let (code, json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&root),
            &args,
        );
        assert_eq!(code, 0, "veloc check failed on {rel}: {json}");
        assert!(json.contains("\"ok\":true"), "{rel}: {json}");
        assert!(json.contains("\"error_count\":0"), "{rel}: {json}");
        if expects_decimals {
            assert!(
                !json.contains("\"checked_decimals\":0,"),
                "expected checked_decimals > 0 for {rel}: {json}"
            );
        }
    }

    let _ = fs::remove_dir_all(wasm_bin.parent().unwrap());
}

#[test]
fn at_36b_veloc_negative_semantics_decimals_mutability_effects_and_deny_unused() {
    let (wasm_bin, native_bin) = build_veloc_pair("at36b");
    let tmp_dir = wasm_bin.parent().unwrap().to_path_buf();

    let cases = [
        (
            "neg_e0201.velo",
            "fn main() -> Int64 {\n    return undeclared_ident\n}\n",
            "E0201",
        ),
        (
            "neg_e0301.velo",
            "fn main() -> Int64 {\n    return \"not an integer\"\n}\n",
            "E0301",
        ),
        (
            "neg_e0302.velo",
            "fn main() -> Float64 {\n    return 0.5\n}\n",
            "E0302",
        ),
        (
            "neg_e0303.velo",
            "fn pair(x: Int64) -> Int64 { return x }\nfn main() -> Int64 {\n    return pair(1, 2)\n}\n",
            "E0303",
        ),
        (
            "neg_e0305.velo",
            "fn main() -> Decimal {\n    return 0.1 / 0.2\n}\n",
            "E0305",
        ),
        (
            "neg_e0306.velo",
            "fn mix(a: Money<USD>, b: Money<PEN>) -> Money<USD> {\n    return a + b\n}\n",
            "E0306",
        ),
        (
            "neg_e0401.velo",
            "fn main() -> Int64 {\n    let x = 10\n    x = 20\n    return x\n}\n",
            "E0401",
        ),
        (
            "neg_e0501.velo",
            "fn main() -> Unit {\n    print(\"denied without effect\")\n}\n",
            "E0501",
        ),
    ];

    for (fname, src, expected_code) in cases {
        let p = tmp_dir.join(fname);
        fs::write(&p, src).unwrap();
        let (code, json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&tmp_dir),
            &["check", p.to_str().unwrap()],
        );
        assert_eq!(code, 1, "expected exit 1 for {fname} ({expected_code}): {json}");
        assert!(json.contains("\"ok\":false"), "{fname}: {json}");
        assert!(
            json.contains(&format!("\"code\":\"{expected_code}\"")),
            "expected `{expected_code}` in {fname}: {json}"
        );
    }

    // W0101 unused Result warning + `--deny unused-result` elevation to error
    let unused_path = tmp_dir.join("unused_result.velo");
    fs::write(
        &unused_path,
        "fn fallible() -> Result<Int64, Error> { return Ok(1) }\nfn main() -> Unit {\n    fallible()\n}\n",
    )
    .unwrap();

    let (warn_code, warn_json) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        std::slice::from_ref(&tmp_dir),
        &["check", unused_path.to_str().unwrap()],
    );
    assert_eq!(warn_code, 0, "expected warning-only exit 0: {warn_json}");
    assert!(warn_json.contains("\"ok\":true"), "{warn_json}");
    assert!(warn_json.contains("\"warning_count\":1"), "{warn_json}");
    assert!(warn_json.contains("\"severity\":\"warning\""), "{warn_json}");
    assert!(warn_json.contains("\"code\":\"W0101\""), "{warn_json}");

    let (deny_code, deny_json) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        std::slice::from_ref(&tmp_dir),
        &["check", "--deny", "unused-result", unused_path.to_str().unwrap()],
    );
    assert_eq!(deny_code, 1, "expected --deny unused-result exit 1: {deny_json}");
    assert!(deny_json.contains("\"ok\":false"), "{deny_json}");
    assert!(deny_json.contains("\"error_count\":1"), "{deny_json}");
    assert!(deny_json.contains("\"severity\":\"error\""), "{deny_json}");
    assert!(deny_json.contains("\"code\":\"W0101\""), "{deny_json}");

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn at_36c_v0_6_cli_abi_preservation_fmt_doc_test() {
    let root = repo_root();
    let bin = velo_bin();

    // 1. `--version` announces `velo 0.6.0` with preserved ABI v0.4.0 (`0x00000400`)
    let ver = Command::new(&bin).arg("--version").output().unwrap();
    assert!(ver.status.success());
    let ver_s = String::from_utf8_lossy(&ver.stdout);
    assert!(
        ver_s.contains(&format!("velo {}", env!("CARGO_PKG_VERSION"))),
        "unexpected --version: {ver_s}"
    );
    assert!(
        ver_s.contains("ABI v0.4.0") && ver_s.contains("0x00000400"),
        "expected preserved additive ABI v0.4.0: {ver_s}"
    );

    // 2. `doctor` reports 0.6.0 compiler, ABI, backends, and active checkers
    let doc = Command::new(&bin).arg("doctor").output().unwrap();
    assert!(doc.status.success());
    let doc_s = String::from_utf8_lossy(&doc.stdout);
    assert!(
        doc_s.contains(&format!("velo {}", env!("CARGO_PKG_VERSION"))),
        "unexpected doctor: {doc_s}"
    );
    assert!(doc_s.contains("v0.4.0 (0x00000400)"), "{doc_s}");

    // 3. `velo fmt --check veloc/src` passes canonically
    let fmt_out = Command::new(&bin)
        .args(["fmt", "--check", root.join("veloc/src").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        fmt_out.status.success(),
        "fmt check failed:\n{}",
        String::from_utf8_lossy(&fmt_out.stderr)
    );

    // 4. `velo test veloc/src/main.velo` passes built-in pure-VELO self-host tests
    let test_out = Command::new(&bin)
        .args(["test", root.join("veloc/src/main.velo").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        test_out.status.success(),
        "velo test failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&test_out.stdout),
        String::from_utf8_lossy(&test_out.stderr)
    );
    let test_s = String::from_utf8_lossy(&test_out.stdout);
    assert!(test_s.contains("2 passed; 0 failed"), "{test_s}");

    // 5. `velo doc veloc/src/checker.velo` emits Markdown API documentation
    let api_doc = Command::new(&bin)
        .args(["doc", root.join("veloc/src/checker.velo").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(api_doc.status.success());
    let api_s = String::from_utf8_lossy(&api_doc.stdout);
    assert!(api_s.contains("check_ast_with_deps"), "{api_s}");
    assert!(api_s.contains("norm_type"), "{api_s}");
}

#[test]
fn at_36d_v0_6_benchmarks_docs_spec_and_clean_repo_metadata() {
    let root = repo_root();

    // 1. VELO-SPEC-032 exists and is VERIFIED
    let spec_path = root.join("SPECIFICATIONS/COMPILER/VELO-SPEC-032-veloc-stage1-checker-and-v0-6-release.md");
    let spec = fs::read_to_string(&spec_path).expect("VELO-SPEC-032 must exist");
    assert!(spec.contains("VERIFIED"), "VELO-SPEC-032 must be VERIFIED");

    // 2. Benchmarks & bilingual RESULTS contain Benchmark 5 + v0.6.0
    assert!(root.join("benchmarks/veloc_self_parse/bench_sample.velo").exists());
    for bench_doc in ["benchmarks/RESULTS.md", "benchmarks/RESULTS.es.md"] {
        let content = fs::read_to_string(root.join(bench_doc)).unwrap();
        assert!(content.contains("v0.6"), "{bench_doc} missing v0.6 history");
        assert!(content.contains("Benchmark 5"), "{bench_doc} missing Benchmark 5");
        assert!(content.contains("veloc/src/checker.velo"), "{bench_doc} missing self-check bench");
    }

    // 3. Bilingual docs & CHANGELOG synchronized to v0.6.0 and M29 / VELO-SPEC-032
    // Living docs track the current workspace release; the CHANGELOG keeps v0.6.0 history.
    let cur = env!("CARGO_PKG_VERSION");
    let doc_checks = [
        ("README.md", &[cur, "veloc"][..]),
        ("README.es.md", &[cur, "veloc"][..]),
        ("docs/GETTING_STARTED.md", &[cur, "veloc"][..]),
        ("docs/GETTING_STARTED.es.md", &[cur, "veloc"][..]),
        ("docs/LANGUAGE_TOUR.md", &[cur][..]),
        ("docs/LANGUAGE_TOUR.es.md", &[cur][..]),
        ("CHANGELOG.md", &["0.6.0", "VELO-SPEC-032"][..]),
        ("CHANGELOG.es.md", &["0.6.0", "VELO-SPEC-032"][..]),
        ("SPECIFICATIONS/REGISTRY.md", &["VELO-SPEC-032", "VERIFIED"][..]),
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
    }

    // 4. Zero-username privacy check across release-touched docs & source trees
    let forbidden_lower = ["d", "a", "v", "i", "m", "u", "r", "i", "l", "l", "o"].concat();
    let scan_paths = [
        "README.md",
        "README.es.md",
        "CHANGELOG.md",
        "CHANGELOG.es.md",
        "benchmarks/RESULTS.md",
        "benchmarks/RESULTS.es.md",
        "benchmarks/veloc_self_parse/bench_sample.velo",
        "veloc/src/checker.velo",
        "veloc/src/main.velo",
        "SPECIFICATIONS/REGISTRY.md",
        "SPECIFICATIONS/COMPILER/VELO-SPEC-032-veloc-stage1-checker-and-v0-6-release.md",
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
