//! Differential diagnostics harness (M35, `VELO-SPEC-038`): Stage 0 (`velo check`, Rust)
//! versus the self-hosted `veloc check` (pure VELO, LLVM Native build).
//!
//! Every program in the corpus is checked by both compilers and the *set of error codes*
//! each reports is compared. Divergences are pinned in `tests/differential/divergences.tsv`
//! (a ratchet): the test fails when a new divergence appears **and** when a pinned one
//! disappears, so every fix to `veloc` must shrink the baseline explicitly.
//!
//! Corpus: `tests/differential/corpus/` (programs extracted from the Stage 0 suites by
//! `tests/differential/generate_corpus.py`), `examples/`, `benchmarks/`, `veloc/src/`, and
//! the standalone `standard_library/core/` modules.
//!
//! Re-pin after an intentional change: `VELO_BLESS=1 cargo test -p velo-acceptance-tests
//! --test differential_diagnostics`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use velo_diagnostics::Severity;
use velo_driver::{CompileOptions, Profile, RunCapabilities, check_file, run_native_with_caps};

const BASELINE: &str = "tests/differential/divergences.tsv";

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

fn collect_velo_files(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if recursive {
                collect_velo_files(&p, true, out);
            }
        } else if p.extension().is_some_and(|x| x == "velo") {
            out.push(p);
        }
    }
}

fn corpus(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_velo_files(&root.join("tests/differential/corpus"), false, &mut files);
    collect_velo_files(&root.join("examples"), true, &mut files);
    collect_velo_files(&root.join("benchmarks"), true, &mut files);
    collect_velo_files(&root.join("veloc/src"), false, &mut files);
    // `std::*` modules backed by `__velo_*` intrinsics are not standalone programs.
    let mut std_files = Vec::new();
    collect_velo_files(&root.join("standard_library/core"), false, &mut std_files);
    files.extend(std_files.into_iter().filter(|p| {
        !fs::read_to_string(p)
            .unwrap_or_default()
            .contains("__velo_")
    }));
    files.sort();
    files.dedup();
    files
}

fn stage0_codes(path: &Path, profile: Profile) -> BTreeSet<String> {
    let opts = CompileOptions {
        profile,
        ..CompileOptions::default()
    };
    match check_file(path, opts) {
        Ok(out) => out
            .diagnostics
            .items()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.code.to_string())
            .collect(),
        Err(e) => BTreeSet::from([format!("IO:{e}")]),
    }
}

fn veloc_codes(veloc: &Path, root: &Path, path: &Path, systems: bool) -> BTreeSet<String> {
    let mut args = vec!["check".to_string()];
    if systems {
        args.push("--profile".into());
        args.push("systems".into());
    }
    args.push(path.to_string_lossy().into_owned());
    let caps = RunCapabilities {
        allow_fs: vec![root.to_path_buf()],
        env_vars: vec![("VELOC_TEST".to_string(), "1".to_string())],
        program_args: args,
        ..RunCapabilities::default()
    };
    let out = run_native_with_caps(veloc, &caps).expect("run veloc check");
    let json = String::from_utf8_lossy(&out.stdout);
    let needle = "\"severity\":\"error\",\"code\":\"";
    let mut codes = BTreeSet::new();
    let mut rest = json.as_ref();
    while let Some(i) = rest.find(needle) {
        rest = &rest[i + needle.len()..];
        if let Some(end) = rest.find('"') {
            codes.insert(rest[..end].to_string());
        }
    }
    if !json.contains("\"ok\":") {
        codes.insert(format!("CRASH:exit={:?}", out.status.code()));
    }
    codes
}

fn join(codes: &BTreeSet<String>) -> String {
    if codes.is_empty() {
        "-".to_string()
    } else {
        codes.iter().cloned().collect::<Vec<_>>().join(",")
    }
}

#[test]
fn m35_differential_stage0_vs_veloc_diagnostics_ratchet() {
    // Stage 0's recursive-descent passes need more than the 2 MiB default test-thread
    // stack on the largest corpus files (`veloc/src/*.velo`); the `velo` CLI runs them on
    // the 8 MiB main thread.
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(run_differential)
        .unwrap()
        .join()
        .unwrap();
}

fn run_differential() {
    let root = repo_root();
    let base = std::env::temp_dir().join(format!("velo_m35_diff_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let veloc = base.join("veloc_native");
    let built = Command::new(velo_bin())
        .args([
            "build",
            "--target",
            "native",
            root.join("veloc/src/main.velo").to_str().unwrap(),
            "-o",
            veloc.to_str().unwrap(),
        ])
        .output()
        .expect("build veloc_native");
    assert!(
        built.status.success(),
        "failed to build veloc_native: {}",
        String::from_utf8_lossy(&built.stderr)
    );

    let files = corpus(&root);
    assert!(
        files.len() > 250,
        "corpus unexpectedly small: {}",
        files.len()
    );

    let mut divergent = BTreeSet::new();
    for path in &files {
        let mut systems = false;
        let mut s0 = stage0_codes(path, Profile::Easy);
        if s0.contains("E0502") {
            systems = true;
            s0 = stage0_codes(path, Profile::Systems);
        }
        let vc = veloc_codes(&veloc, &root, path, systems);
        if s0 != vc {
            let rel = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            divergent.insert(format!("{rel}\t{}\t{}", join(&s0), join(&vc)));
        }
    }
    let _ = fs::remove_dir_all(&base);

    let header = "# path\tstage0_error_codes\tveloc_error_codes (M35 differential baseline; regenerate with VELO_BLESS=1)";
    let actual: Vec<String> = divergent.into_iter().collect();
    let baseline_path = root.join(BASELINE);
    println!(
        "differential corpus: {} files, {} matching, {} divergent",
        files.len(),
        files.len() - actual.len(),
        actual.len()
    );

    if std::env::var("VELO_BLESS").is_ok_and(|v| v == "1") {
        let mut text = String::from(header);
        text.push('\n');
        for l in &actual {
            text.push_str(l);
            text.push('\n');
        }
        fs::write(&baseline_path, text).unwrap();
        return;
    }

    let pinned: BTreeSet<String> = fs::read_to_string(&baseline_path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    let actual_set: BTreeSet<String> = actual.into_iter().collect();
    let new: Vec<_> = actual_set.difference(&pinned).collect();
    let gone: Vec<_> = pinned.difference(&actual_set).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "differential baseline drift.\n\nNEW divergences (fix veloc or Stage 0):\n{}\n\nRESOLVED/changed divergences (re-pin with VELO_BLESS=1):\n{}\n",
        new.iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        gone.iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    );
}
