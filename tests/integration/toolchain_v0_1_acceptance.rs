//! Acceptance Tests M6: Full Developer Workflow (`velo new`, `velo init`, `velo test`, `velo fmt`, `velo.toml`).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn velo_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/debug/velo")
}

fn native_rt_lib() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/debug/libvelo_rt_ffi.a")
}

#[test]
fn m6_end_to_end_project_workflow_new_check_run_test_fmt() {
    let base = std::env::temp_dir().join(format!("velo_m6_proj_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    // 1. `velo new finance_app`
    let new_out = Command::new(velo_bin())
        .current_dir(&base)
        .args(["new", "finance_app"])
        .output()
        .expect("velo new");
    assert!(
        new_out.status.success(),
        "velo new failed: {}",
        String::from_utf8_lossy(&new_out.stderr)
    );
    let proj_dir = base.join("finance_app");
    assert!(proj_dir.join("velo.toml").exists());
    assert!(proj_dir.join("src/main.velo").exists());
    assert!(proj_dir.join("tests/basic_test.velo").exists());

    // 2. `velo check` without args uses `velo.toml`
    let check_out = Command::new(velo_bin())
        .current_dir(&proj_dir)
        .arg("check")
        .output()
        .expect("velo check");
    assert!(
        check_out.status.success(),
        "velo check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    // 3. `velo run` without args runs `src/main.velo` inside WASI sandbox
    let run_out = Command::new(velo_bin())
        .current_dir(&proj_dir)
        .arg("run")
        .output()
        .expect("velo run");
    assert!(run_out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&run_out.stdout),
        "Hello from finance_app (VELO)\n"
    );

    // 4. `velo test` discovers and runs tests in `tests/` (WASM sandbox)
    let test_wasm = Command::new(velo_bin())
        .current_dir(&proj_dir)
        .arg("test")
        .output()
        .expect("velo test wasm");
    assert!(
        test_wasm.status.success(),
        "velo test failed: {}",
        String::from_utf8_lossy(&test_wasm.stderr)
    );
    let tw_stdout = String::from_utf8_lossy(&test_wasm.stdout);
    assert!(tw_stdout.contains("test_exact_decimal_addition ... ok"));
    assert!(tw_stdout.contains("test_bankers_rounding ... ok"));
    assert!(tw_stdout.contains("2 passed; 0 failed"));

    // 5. `velo test --target native` runs the exact same tests natively via LLVM!
    let test_native = Command::new(velo_bin())
        .current_dir(&proj_dir)
        .env("VELO_NATIVE_RT", native_rt_lib())
        .args(["test", "--target", "native"])
        .output()
        .expect("velo test native");
    assert!(
        test_native.status.success(),
        "velo test native failed: {}",
        String::from_utf8_lossy(&test_native.stderr)
    );
    assert!(String::from_utf8_lossy(&test_native.stdout).contains("2 passed; 0 failed"));

    // 6. `velo fmt --check` passes cleanly on freshly generated project
    let fmt_ok = Command::new(velo_bin())
        .current_dir(&proj_dir)
        .args(["fmt", "--check"])
        .output()
        .expect("velo fmt --check");
    assert!(
        fmt_ok.status.success(),
        "scaffolded project should already be canonically formatted: {}",
        String::from_utf8_lossy(&fmt_ok.stdout)
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn m6_velo_test_reports_failing_assertion_with_nonzero_exit() {
    let f = std::env::temp_dir().join(format!("velo_m6_fail_test_{}.velo", std::process::id()));
    let src = r#"
fn test_passes() -> Unit {
    assert(0.1 + 0.2 == 0.3)
}

fn test_fails() -> Unit {
    assert(1 == 2)
}
"#;
    fs::write(&f, src).unwrap();
    let out = Command::new(velo_bin())
        .args(["test", f.to_str().unwrap()])
        .output()
        .expect("velo test fail case");
    let _ = fs::remove_file(&f);

    assert!(!out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("test_passes ... ok"));
    assert!(stdout.contains("test_fails ... FAILED"));
    assert!(stdout.contains("1 passed; 1 failed"));
}

#[test]
fn m6_velo_fmt_formats_and_preserves_decimal_scales_and_comments() {
    let f = std::env::temp_dir().join(format!("velo_m6_fmt_{}.velo", std::process::id()));
    let messy = "// exact scale preserved\nfn main()->Unit{\nlet x=0.100\nlet y=0.200\nassert(x+y==0.300)\n}\n";
    fs::write(&f, messy).unwrap();

    // `--check` must fail before formatting
    let pre = Command::new(velo_bin())
        .args(["fmt", "--check", f.to_str().unwrap()])
        .output()
        .expect("velo fmt --check before");
    assert!(!pre.status.success());

    // Format in place
    let fmt = Command::new(velo_bin())
        .args(["fmt", f.to_str().unwrap()])
        .output()
        .expect("velo fmt");
    assert!(fmt.status.success());

    let after = fs::read_to_string(&f).unwrap();
    assert!(after.contains("// exact scale preserved"));
    assert!(after.contains("let x = 0.100"));
    assert!(after.contains("assert(x + y == 0.300)"));

    // `--check` must pass after formatting (idempotent)
    let post = Command::new(velo_bin())
        .args(["fmt", "--check", f.to_str().unwrap()])
        .output()
        .expect("velo fmt --check after");
    let _ = fs::remove_file(&f);
    assert!(post.status.success());
}
