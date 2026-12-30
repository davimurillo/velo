//! Acceptance Tests for M21 (`VELO-SPEC-024`, `v0.4.0` Release & Self-Hosting Readiness):
//! - `AT-28a`: Bit-for-bit WASM vs LLVM Native parity (`O0`/`O1`) of the pure-VELO mini-compiler
//!   (`examples/self_host_mini_compiler.velo`) reading a real source file from disk under `--allow-fs`
//!   and `--env`, verifying SHA-256 source digest, lexing `Bytes`, recursive `Box<Expr>` AST parsing,
//!   `HashSet`/`HashMap` symbol resolution, exact 128-bit `Decimal` evaluation, and `Arena::reset_zeroize`.
//! - `AT-28b`: Deterministic error handling inside the pure-VELO mini-compiler (undefined variable -> 13,
//!   unclosed paren -> 5, invalid token -> 5) across both backends + `velo --version` / `velo doctor`
//!   reporting `0.4.0` and `ABI v0.4.0 (0x00000400)`.
//! - `AT-28c`: `velo fmt --check` on `examples/self_host_mini_compiler.velo` and `velo doc` over
//!   all 9 `standard_library/core` modules (`math`, `finance`, `text`, `hash`, `fs`, `io`, `env`,
//!   `process`, `crypto`).

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity_with_caps;
use velo_driver::{CompileOptions, RunCapabilities};
use velo_optimizer::OptLevel;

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

#[test]
fn at_28a_pure_velo_mini_compiler_reads_disk_source_and_evaluates_exact_decimal_parity() {
    let sandbox = std::env::temp_dir().join(format!("velo_m21_selfhost_{}", std::process::id()));
    let _ = fs::remove_dir_all(&sandbox);
    fs::create_dir_all(&sandbox).expect("create sandbox");

    let prog_file = sandbox.join("invoice.expr");
    let prog_text = "let price = 19.99; let qty = 3; let tax = 0.18; let sub = price * qty; sub + sub * tax - -(0.0046)";
    fs::write(&prog_file, prog_text).expect("write expression program");

    let compiler_src = fs::read_to_string(repo_root().join("examples/self_host_mini_compiler.velo"))
        .expect("read self_host_mini_compiler.velo");

    let caps = RunCapabilities {
        allow_fs: vec![sandbox.clone()],
        env_vars: vec![("VELO_SELF_HOST".to_string(), "1".to_string())],
        program_args: vec![prog_file.to_string_lossy().to_string()],
        ..RunCapabilities::default()
    };

    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity_with_caps(
            "self_host_mini_compiler.velo",
            &compiler_src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
            &caps,
        );
        assert!(
            out.status.success(),
            "self_host_mini_compiler failed at {opt_level:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<&str> = stdout.trim().lines().collect();
        assert_eq!(lines.len(), 2, "expected digest + result, got: {stdout:?}");
        assert_eq!(lines[0].len(), 64, "expected 64-char SHA-256 hex digest");
        // 19.99 * 3 = 59.97; 59.97 * 0.18 = 10.7946; 59.97 + 10.7946 + 0.0046 = 70.7692
        assert_eq!(lines[1], "70.7692");
    }

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn at_28b_pure_velo_mini_compiler_diagnostics_and_cli_v0_4_0_metadata() {
    let sandbox = std::env::temp_dir().join(format!("velo_m21_errs_{}", std::process::id()));
    let _ = fs::remove_dir_all(&sandbox);
    fs::create_dir_all(&sandbox).expect("create sandbox");

    let compiler_src = fs::read_to_string(repo_root().join("examples/self_host_mini_compiler.velo"))
        .expect("read self_host_mini_compiler.velo");

    let err_cases: [(&str, &str, i32); 3] = [
        ("undef_var.expr", "let x = 1.0; x + missing", 13),
        ("unclosed.expr", "(1.0 + 2.0", 5),
        ("bad_tok.expr", "1.0 @ 2.0", 5),
    ];

    for (fname, content, expected_exit) in err_cases {
        let p = sandbox.join(fname);
        fs::write(&p, content).expect("write bad expr");
        let caps = RunCapabilities {
            allow_fs: vec![sandbox.clone()],
            env_vars: vec![("VELO_ERR_TEST".to_string(), "1".to_string())],
            program_args: vec![p.to_string_lossy().to_string()],
            ..RunCapabilities::default()
        };
        let out = assert_wasm_and_native_parity_with_caps(
            fname,
            &compiler_src,
            CompileOptions::default(),
            &caps,
        );
        assert_eq!(
            out.status.code(),
            Some(expected_exit),
            "{fname} expected exit code {expected_exit}, got {:?}",
            out.status.code()
        );
    }

    let _ = fs::remove_dir_all(&sandbox);

    // Verify CLI `--version` and `doctor` report current release version and VELO_ABI_V0_4
    let ver = Command::new(velo_bin())
        .arg("--version")
        .output()
        .expect("run velo --version");
    assert!(ver.status.success());
    let ver_s = String::from_utf8_lossy(&ver.stdout);
    assert!(
        ver_s.contains(&format!("velo {}", env!("CARGO_PKG_VERSION"))) && ver_s.contains("ABI v0.4.0") && ver_s.contains("0x00000400"),
        "unexpected --version output: {ver_s}"
    );

    let doc_out = Command::new(velo_bin())
        .arg("doctor")
        .output()
        .expect("run velo doctor");
    assert!(doc_out.status.success());
    let doc_s = String::from_utf8_lossy(&doc_out.stdout);
    assert!(
        doc_s.contains(&format!("velo {}", env!("CARGO_PKG_VERSION"))) && doc_s.contains("v0.4.0 (0x00000400)"),
        "unexpected doctor output: {doc_s}"
    );
}

#[test]
fn at_28c_fmt_check_self_host_and_velo_doc_all_nine_std_modules() {
    let example = repo_root().join("examples/self_host_mini_compiler.velo");
    let fmt_out = Command::new(velo_bin())
        .args(["fmt", "--check", example.to_str().unwrap()])
        .output()
        .expect("run velo fmt --check");
    assert!(
        fmt_out.status.success(),
        "`velo fmt --check examples/self_host_mini_compiler.velo` failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&fmt_out.stdout),
        String::from_utf8_lossy(&fmt_out.stderr)
    );

    // Verify `velo doc standard_library/core` succeeds and covers all 9 std modules
    let out_md = std::env::temp_dir().join(format!("velo_m21_std_doc_{}.md", std::process::id()));
    let doc_run = Command::new(velo_bin())
        .args([
            "doc",
            repo_root().join("standard_library/core").to_str().unwrap(),
            "-o",
            out_md.to_str().unwrap(),
        ])
        .output()
        .expect("run velo doc");
    assert!(
        doc_run.status.success(),
        "`velo doc standard_library/core` failed: {}",
        String::from_utf8_lossy(&doc_run.stderr)
    );
    let md = fs::read_to_string(&out_md).expect("read generated std api markdown");
    let _ = fs::remove_file(&out_md);
    for expected in [
        "math.velo",
        "finance.velo",
        "text.velo",
        "hash.velo",
        "fs.velo",
        "io.velo",
        "env.velo",
        "process.velo",
        "crypto.velo",
        "sha256_hex",
        "read_to_string",
        "random_bytes",
        "zeroize",
        "ct_select_i16",
    ] {
        assert!(
            md.contains(expected),
            "generated `velo doc` missing `{expected}`"
        );
    }
}
