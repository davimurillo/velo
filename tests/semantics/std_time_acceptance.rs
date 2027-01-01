//! Acceptance tests for `std::time` (`VELO-SPEC-044`). Expected dates were computed with Python's
//! `datetime` module, not with VELO.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, RunCapabilities, run_wasm_with_caps};

const DATES: &str = include_str!("fixtures/std_time_values.velo");
const DATES_OUTPUT: &str = include_str!("fixtures/std_time_values.txt");
const CLOCK: &str = r#"import std::time { Date, now, today }

fn main() -> Result<Unit, Error> effects [io.stdout, clock.read] {
    let moment = now()?
    let d = today()?
    let start = Date::new(2025, 1, 1)?
    assert(start.is_before(&d))
    print(moment.to_millis())
    return Ok(())
}
"#;
const PERMISSION_DENIED: i32 = 14;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn velo() -> Command {
    Command::new(repo_root().join("target/debug/velo"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("velo_std_time_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// The program printed the current time in milliseconds, give or take a minute.
fn assert_current_time(out: &Output) {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let printed: i128 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
    let actual = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i128;
    assert!((actual - printed).abs() < 60_000, "{printed} vs {actual}");
}

#[test]
fn dates_match_reference_values() {
    let out = assert_wasm_and_native_parity("std_time_values", DATES, CompileOptions::default());
    assert_eq!(String::from_utf8_lossy(&out.stdout), DATES_OUTPUT);
}

#[test]
fn clock_needs_the_effect_and_the_permission() {
    let dir = temp_dir("clock");
    let src = dir.join("clock.velo");
    fs::write(&src, CLOCK).unwrap();
    for target in ["wasm32-wasi", "native"] {
        let run = |extra: &[&str]| {
            velo().args(["run", "--target", target]).args(extra).arg(&src).output().unwrap()
        };
        assert_current_time(&run(&["--allow-clock"]));
        assert_eq!(run(&[]).status.code(), Some(PERMISSION_DENIED), "{target}");
        assert_eq!(run(&["--allow-random"]).status.code(), Some(PERMISSION_DENIED), "{target}");
    }
    let undeclared = dir.join("undeclared.velo");
    fs::write(&undeclared, CLOCK.replace(", clock.read", "")).unwrap();
    let out = velo().arg("check").arg(&undeclared).output().unwrap();
    assert!(!out.status.success());
    let text = [out.stdout, out.stderr].concat();
    assert!(String::from_utf8_lossy(&text).contains("E0501"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn veloc_compiles_dates_and_the_clock() {
    let root = repo_root();
    let dir = temp_dir("veloc");
    let veloc = dir.join("veloc.wasm");
    let build = velo()
        .arg("build")
        .arg(root.join("veloc/src/main.velo"))
        .arg("-o")
        .arg(&veloc)
        .output()
        .expect("build veloc");
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));

    let compile = |name: &str, src: &str| {
        let input = dir.join(format!("{name}.velo"));
        let output = dir.join(format!("{name}.wasm"));
        fs::write(&input, src).unwrap();
        let caps = RunCapabilities {
            allow_fs: vec![dir.clone(), root.clone()],
            env_vars: vec![(
                "VELO_STDLIB_DIR".to_string(),
                root.join("standard_library").to_str().unwrap().to_string(),
            )],
            program_args: ["build", input.to_str().unwrap(), "-o", output.to_str().unwrap()]
                .map(String::from)
                .to_vec(),
            ..RunCapabilities::default()
        };
        let out = run_wasm_with_caps(&veloc, &caps).expect("run veloc");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        output
    };

    let dates = run_wasm_with_caps(&compile("dates", DATES), &RunCapabilities::default()).unwrap();
    assert_eq!(String::from_utf8_lossy(&dates.stdout), DATES_OUTPUT);

    let clock = compile("clock", CLOCK);
    let allowed = RunCapabilities { allow_clock: true, ..RunCapabilities::default() };
    assert_current_time(&run_wasm_with_caps(&clock, &allowed).unwrap());
    let denied = run_wasm_with_caps(&clock, &RunCapabilities::default()).unwrap();
    assert_eq!(denied.status.code(), Some(PERMISSION_DENIED));
    let _ = fs::remove_dir_all(&dir);
}
