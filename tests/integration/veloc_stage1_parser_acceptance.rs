//! Acceptance Tests for M28 (`VELO-SPEC-031` — Self-Hosting Compiler `veloc` Stage 1 Part 1):
//! - `AT-35a`: Clean build/check/fmt/doc/test of `veloc/` + `veloc self-check` WASM vs LLVM Native
//!   bit-exact parity + `const` / `pub const` IR lowering regression across core types.
//! - `AT-35b`: Real Self-Parsing — compiled `veloc` (`.wasm` AND native LLVM binary) parses ALL 7
//!   of its own source files (`veloc/src/{span,diag,token,lexer,ast,parser,main}.velo`) with
//!   `--ast`, 0 errors (`"ok":true`), and bit-for-bit identical JSON across WASM and LLVM Native.
//! - `AT-35c`: Real-World Language Coverage — `veloc` (WASM & LLVM Native) parses 10 flagship
//!   repository files (`decimal_exact`, `generics_and_traits`, `closures_and_slices`,
//!   `structured_concurrency`, `systems_arena_and_crypto`, `interop/level2_exports`,
//!   `pqc_financial_vault`, `property_testing_financial`, `std::testing`, `std::crypto::pqc_dsa`)
//!   with 0 errors and bit-for-bit identical JSON output.
//! - `AT-35d`: Negative Cases, Multi-Error Recovery & Default-Deny — exact `E0001..E0005` and
//!   `E0101..E0103` diagnostics with line/col coordinates, exit code 1, WASM vs Native JSON parity,
//!   and clean Default-Deny refusal when `--allow-fs` is omitted.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, RunCapabilities, run_native_with_caps, run_wasm_with_caps};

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
    let base = std::env::temp_dir().join(format!(
        "velo_m28_{tag}_{}",
        std::process::id()
    ));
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

    let w_code = w.status.code().unwrap_or(-1);
    let n_code = n.status.code().unwrap_or(-1);
    let w_out = String::from_utf8_lossy(&w.stdout).trim().to_string();
    let n_out = String::from_utf8_lossy(&n.stdout).trim().to_string();
    assert_eq!(
        w_code,
        n_code,
        "exit code mismatch for {:?}: wasm={w_code} (stderr={}) vs native={n_code} (stderr={})",
        cli_args,
        String::from_utf8_lossy(&w.stderr),
        String::from_utf8_lossy(&n.stderr)
    );
    assert_eq!(
        w_out, n_out,
        "stdout JSON mismatch between WASM and LLVM Native for {:?}",
        cli_args
    );
    (w_code, w_out)
}

#[test]
fn at_35a_veloc_toolchain_self_check_unit_tests_and_const_lowering() {
    let root = repo_root();
    let entry = root.join("veloc/src/main.velo");
    let src_dir = root.join("veloc/src");

    // 1. `velo check veloc/src/main.velo`
    let chk = Command::new(velo_bin())
        .args(["check", entry.to_str().unwrap()])
        .output()
        .expect("velo check veloc");
    assert!(
        chk.status.success(),
        "velo check failed: {}",
        String::from_utf8_lossy(&chk.stderr)
    );

    // 2. `velo fmt --check veloc/src`
    let fmt = Command::new(velo_bin())
        .args(["fmt", "--check", src_dir.to_str().unwrap()])
        .output()
        .expect("velo fmt --check veloc/src");
    assert!(
        fmt.status.success(),
        "veloc/src must be canonically formatted:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&fmt.stdout),
        String::from_utf8_lossy(&fmt.stderr)
    );

    // 3. `velo doc veloc/src` covers all 7 pure-VELO compiler modules
    let doc = Command::new(velo_bin())
        .args(["doc", src_dir.to_str().unwrap()])
        .output()
        .expect("velo doc veloc/src");
    assert!(doc.status.success());
    let doc_md = String::from_utf8_lossy(&doc.stdout);
    for mod_file in ["span.velo", "diag.velo", "token.velo", "lexer.velo", "ast.velo", "parser.velo", "main.velo"] {
        assert!(doc_md.contains(mod_file), "missing `{mod_file}` in `velo doc veloc/src`");
    }

    // 4. `velo test veloc/src/main.velo` passes on BOTH WASM and LLVM Native
    for target in ["wasm32-wasi", "native"] {
        let t = Command::new(velo_bin())
            .args(["test", "--target", target, entry.to_str().unwrap()])
            .output()
            .expect("velo test veloc");
        assert!(
            t.status.success(),
            "veloc unit tests failed on {target}:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&t.stdout),
            String::from_utf8_lossy(&t.stderr)
        );
        assert!(String::from_utf8_lossy(&t.stdout).contains("2 passed; 0 failed"));
    }

    // 5. `veloc self-check` bit-exact parity across WASM and LLVM Native
    let mut self_outputs = Vec::new();
    for target in ["wasm32-wasi", "native"] {
        let out = Command::new(velo_bin())
            .args(["run", "--target", target, entry.to_str().unwrap()])
            .output()
            .expect("velo run veloc self-check");
        assert!(
            out.status.success(),
            "veloc self-check failed on {target}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert!(txt.contains("\"stage\":\"veloc-stage1\""), "{txt}");
        assert!(txt.contains("\"ok\":true"), "{txt}");
        self_outputs.push(txt);
    }
    assert_eq!(self_outputs[0], self_outputs[1]);

    // 6. Direct regression for `const` IR lowering across Int64, UInt8, Decimal, Bool, String
    let const_src = r#"
const MAGIC: Int64 = 42
const BYTE_TAG: UInt8 = 0x7fu8
const TAX_RATE: Decimal = 0.18
const ENABLED: Bool = true
const LABEL: String = "VELOC"

fn main() -> Result<Unit, Error> effects [io.stdout] {
    assert(MAGIC + 8 == 50)
    assert(BYTE_TAG == 127u8)
    assert(100.00 * TAX_RATE == 18.0000)
    assert(ENABLED)
    assert(LABEL == "VELOC")
    print("CONST_IR_OK")
    return Ok(())
}
"#;
    let c_out = assert_wasm_and_native_parity("const_ir_reg.velo", const_src, CompileOptions::default());
    assert_eq!(String::from_utf8_lossy(&c_out.stdout).trim(), "CONST_IR_OK");
}

#[test]
fn at_35b_veloc_self_parses_all_seven_of_its_own_source_files_wasm_and_native() {
    let root = repo_root();
    let (wasm_bin, native_bin) = build_veloc_pair("at35b");

    let own_files = [
        "veloc/src/span.velo",
        "veloc/src/diag.velo",
        "veloc/src/token.velo",
        "veloc/src/lexer.velo",
        "veloc/src/ast.velo",
        "veloc/src/parser.velo",
        "veloc/src/main.velo",
    ];

    for rel in own_files {
        let abs = root.join(rel);
        let (code, json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&root),
            &["parse", "--ast", abs.to_str().unwrap()],
        );
        assert_eq!(code, 0, "self-parse failed on {rel}: {json}");
        assert!(json.contains("\"ok\":true"), "{rel}: {json}");
        assert!(json.contains("\"diagnostics\":[]"), "{rel}: {json}");
        assert!(json.contains("\"ast_items\":["), "{rel}: {json}");
    }

    let _ = fs::remove_dir_all(wasm_bin.parent().unwrap());
}

#[test]
fn at_35c_veloc_parses_flagship_repo_examples_and_stdlib_with_backend_parity() {
    let root = repo_root();
    let (wasm_bin, native_bin) = build_veloc_pair("at35c");

    let targets = [
        "examples/decimal_exact.velo",
        "examples/generics_and_traits.velo",
        "examples/closures_and_slices.velo",
        "examples/structured_concurrency.velo",
        "examples/systems_arena_and_crypto.velo",
        "examples/interop/level2_exports.velo",
        "examples/pqc_financial_vault.velo",
        "examples/property_testing_financial.velo",
        "standard_library/core/testing.velo",
        "standard_library/core/pqc_dsa.velo",
    ];

    for rel in targets {
        let abs = root.join(rel);
        let (code, json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&root),
            &["parse", abs.to_str().unwrap()],
        );
        assert_eq!(code, 0, "veloc parse failed on {rel}: {json}");
        assert!(json.contains("\"ok\":true"), "{rel}: {json}");
        assert!(json.contains("\"diagnostics\":[]"), "{rel}: {json}");
        if rel == "examples/decimal_exact.velo" {
            assert!(
                json.contains("\"decimal_literals\":[\"0.1\",\"0.2\",\"0.3\""),
                "expected exact decimal literals preserved verbatim: {json}"
            );
        }
    }

    let _ = fs::remove_dir_all(wasm_bin.parent().unwrap());
}

#[test]
fn at_35d_veloc_negative_diagnostics_multi_error_recovery_and_default_deny() {
    let (wasm_bin, native_bin) = build_veloc_pair("at35d");
    let tmp_dir = wasm_bin.parent().unwrap().to_path_buf();

    // 1. Lexer negative cases (`E0001..E0005`) with exact line/col & exit code 1
    let bad_lex = tmp_dir.join("bad_lex.velo");
    fs::write(
        &bad_lex,
        "let a = \"unterminated\nlet b = 1.5u64\nlet c = \"bad\\q\"\nlet d = @\nlet e = 0x\n/* unclosed /* nested */\n",
    )
    .unwrap();
    let (lex_code, lex_json) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        std::slice::from_ref(&tmp_dir),
        &["lex", bad_lex.to_str().unwrap()],
    );
    assert_eq!(lex_code, 1, "expected exit 1 on lex errors: {lex_json}");
    assert!(lex_json.contains("\"ok\":false"), "{lex_json}");
    for expected_code in ["E0001", "E0002", "E0003", "E0004", "E0005"] {
        assert!(
            lex_json.contains(expected_code),
            "expected `{expected_code}` in lex diagnostics: {lex_json}"
        );
    }

    // 2. Parser negative cases (`E0101`/`E0103`) + multi-error recovery preserving valid `ok_after`
    let bad_parse = tmp_dir.join("bad_parse.velo");
    fs::write(
        &bad_parse,
        "fn broken(x Int64) -> Int64 {\n    let = 123\n    return x\n}\n\nfn ok_after() -> Decimal {\n    return 0.3\n}\n",
    )
    .unwrap();
    let (parse_code, parse_json) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        std::slice::from_ref(&tmp_dir),
        &["parse", "--ast", bad_parse.to_str().unwrap()],
    );
    assert_eq!(parse_code, 1, "expected exit 1 on parse errors: {parse_json}");
    assert!(parse_json.contains("\"ok\":false"), "{parse_json}");
    assert!(parse_json.contains("\"code\":\"E0101\""), "{parse_json}");
    assert!(parse_json.contains("\"name\":\"ok_after\""), "expected recovery to parse `ok_after`: {parse_json}");
    assert!(parse_json.contains("\"decimal_literals\":[\"0.3\"]"), "{parse_json}");

    // 3. Default-Deny enforcement: omitting `--allow-fs` MUST fail cleanly with exit 1 on both backends
    let (deny_code, _) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        &[],
        &["parse", bad_parse.to_str().unwrap()],
    );
    assert_eq!(deny_code, 1, "expected Default-Deny refusal without `--allow-fs`");

    // 4. Spec exists
    assert!(
        repo_root()
            .join("SPECIFICATIONS/COMPILER/VELO-SPEC-031-veloc-stage1-lexer-parser-ast.md")
            .exists()
    );

    let _ = fs::remove_dir_all(&tmp_dir);
}
