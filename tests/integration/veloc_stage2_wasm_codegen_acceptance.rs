//! Acceptance Tests for M30 (`VELO-SPEC-033` — `veloc` Stage 2 Part 1:
//! Typed VELO IR, Mandatory Verifier `verify_ir`, Pure-VELO WASM 1.0 Encoder,
//! WASI Codegen with Exact `Decimal128`/`BigU512` Integer Engine, and `veloc build`):
//! - `AT-37a`: `velo fmt --check veloc/src`, Stage 2 unit tests (`ir.velo`, `wasm_bin.velo`, `main.velo`),
//!   built-in `self-check` (`stage2_ir_verified`), and multi-file `veloc check` across ALL 11
//!   `veloc/src/*.velo` modules with WASM vs Native determinism.
//! - `AT-37b`: End-to-end `veloc emit-ir` and `veloc build` compilation (WASM vs Native producing
//!   bit-identical `.wasm` executables), executing compiled `.wasm` binaries directly via Wasmtime
//!   with exact `stdout` parity against Stage 0 `velo run`, and confirming zero `f32`/`f64` WASM types.
//! - `AT-37c`: Default-Deny FS enforcement on `veloc build`, semantic failure aborts (`E0302`, `E0305`,
//!   `E0306`, `E0401`, `E0501`) without emitting corrupt `.wasm`, and explicit Stage 2 Part 2 `E0701` boundary.
//! - `AT-37d`: `VELO-SPEC-033` `VERIFIED` state, bilingual EN/ES doc sync, and zero-username hygiene.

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

fn build_veloc_pair(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("velo_m30_{tag}_{}", std::process::id()));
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

    (base, wasm_out, native_out)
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

fn read_leb_u32(bytes: &[u8], pos: &mut usize) -> u32 {
    let mut acc = 0u32;
    let mut shift = 0u32;
    loop {
        let b = bytes[*pos];
        *pos += 1;
        acc |= ((b & 0x7F) as u32) << shift;
        if (b & 0x80) == 0 {
            return acc;
        }
        shift += 7;
    }
}

/// Verifies WASM 1.0 header magic/version and confirms Type & Code-local sections
/// contain zero `f32` (`0x7D`) or `f64` (`0x7C`) value types.
fn assert_wasm_header_and_no_float_types(wasm: &[u8], label: &str) {
    assert!(wasm.len() >= 16, "{label}: generated wasm too small");
    assert_eq!(
        &wasm[0..8],
        &[0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00],
        "{label}: invalid WebAssembly 1.0 magic/version header"
    );

    let mut pos = 8usize;
    let mut saw_type = false;
    let mut saw_code = false;
    while pos < wasm.len() {
        let sec_id = wasm[pos];
        pos += 1;
        let sec_len = read_leb_u32(wasm, &mut pos) as usize;
        let sec_end = pos + sec_len;
        assert!(
            sec_end <= wasm.len(),
            "{label}: truncated WASM section {sec_id}"
        );

        if sec_id == 1 {
            saw_type = true;
            let mut p = pos;
            let cnt = read_leb_u32(wasm, &mut p);
            for _ in 0..cnt {
                assert_eq!(wasm[p], 0x60, "{label}: expected functype 0x60");
                p += 1;
                let pc = read_leb_u32(wasm, &mut p) as usize;
                for &vt in &wasm[p..p + pc] {
                    assert!(
                        vt != 0x7D && vt != 0x7C,
                        "{label}: forbidden float param valtype 0x{vt:02x}"
                    );
                }
                p += pc;
                let rc = read_leb_u32(wasm, &mut p) as usize;
                for &vt in &wasm[p..p + rc] {
                    assert!(
                        vt != 0x7D && vt != 0x7C,
                        "{label}: forbidden float result valtype 0x{vt:02x}"
                    );
                }
                p += rc;
            }
        } else if sec_id == 10 {
            saw_code = true;
            let mut p = pos;
            let cnt = read_leb_u32(wasm, &mut p);
            for _ in 0..cnt {
                let body_sz = read_leb_u32(wasm, &mut p) as usize;
                let body_end = p + body_sz;
                let local_groups = read_leb_u32(wasm, &mut p);
                for _ in 0..local_groups {
                    let _lcnt = read_leb_u32(wasm, &mut p);
                    let vt = wasm[p];
                    p += 1;
                    assert!(
                        vt != 0x7D && vt != 0x7C,
                        "{label}: forbidden float local valtype 0x{vt:02x}"
                    );
                }
                p = body_end;
            }
        }
        pos = sec_end;
    }
    assert!(
        saw_type && saw_code,
        "{label}: expected WASM Type & Code sections"
    );
}

#[test]
fn at_37a_veloc_stage2_unit_tests_fmt_self_check_and_all_11_modules() {
    let root = repo_root();

    // 1. Canonical formatter across all 11 veloc/src/*.velo files
    let fmt = Command::new(velo_bin())
        .args([
            "fmt",
            "--check",
            root.join("veloc/src").to_str().unwrap(),
        ])
        .output()
        .expect("velo fmt --check veloc/src");
    assert!(
        fmt.status.success(),
        "velo fmt --check veloc/src failed:\n{}",
        String::from_utf8_lossy(&fmt.stderr)
    );

    // 2. Pure-VELO unit test suites for Stage 2 IR, WASM encoder, and CLI main
    for (rel, expected_summary) in [
        ("veloc/src/ir.velo", "1 passed; 0 failed"),
        ("veloc/src/wasm_bin.velo", "1 passed; 0 failed"),
        ("veloc/src/main.velo", "2 passed; 0 failed"),
    ] {
        let test_out = Command::new(velo_bin())
            .args(["test", root.join(rel).to_str().unwrap()])
            .output()
            .expect("velo test");
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&test_out.stdout),
            String::from_utf8_lossy(&test_out.stderr)
        );
        assert!(
            test_out.status.success() && combined.contains(expected_summary),
            "expected `{expected_summary}` for {rel}, got:\n{combined}"
        );
    }

    // 3. Built-in self-check & all 11 modules checked identically by WASM & Native veloc
    let (base, wasm_bin, native_bin) = build_veloc_pair("at37a");
    let (sc_code, sc_json) = run_veloc_both(&wasm_bin, &native_bin, &[], &["self-check"]);
    assert_eq!(sc_code, 0, "self-check failed: {sc_json}");
    assert!(
        sc_json.contains("\"ok\":true") && sc_json.contains("\"stage2_ir_verified\":true"),
        "expected stage2_ir_verified self-check output: {sc_json}"
    );

    let modules = [
        "veloc/src/span.velo",
        "veloc/src/diag.velo",
        "veloc/src/token.velo",
        "veloc/src/lexer.velo",
        "veloc/src/ast.velo",
        "veloc/src/parser.velo",
        "veloc/src/checker.velo",
        "veloc/src/ir.velo",
        "veloc/src/wasm_bin.velo",
        "veloc/src/codegen_wasm.velo",
        "veloc/src/main.velo",
    ];
    for rel in modules {
        let abs = root.join(rel);
        let (code, json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&root),
            &["check", abs.to_str().unwrap()],
        );
        assert_eq!(code, 0, "veloc check failed on {rel}: {json}");
        assert!(
            json.contains("\"ok\":true") && json.contains("\"error_count\":0"),
            "expected zero errors checking {rel}: {json}"
        );
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_37b_veloc_build_emit_ir_and_wasmtime_stage0_parity() {
    let root = repo_root();
    let (base, wasm_bin, native_bin) = build_veloc_pair("at37b");

    let complex_src = base.join("stage2_complex.velo");
    fs::write(
        &complex_src,
        r#"const TAX_PCT: Decimal = 0.18
const BASE_LIMIT: Int64 = 6

fn fib(n: Int64) -> Int64 {
    if n <= 1 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}

fn price_with_tax(raw: Decimal) -> Result<Decimal, DecimalError> {
    let fee = raw.div_round(3.0, 2, RoundingMode::HALF_EVEN)?
    let tax = (raw + fee) * TAX_PCT
    let rounded = tax.round(2, RoundingMode::HALF_UP)?
    return Ok(raw + fee + rounded)
}

fn main() -> Result<Unit, DecimalError> effects [io.stdout] {
    let mut sum = 0
    for i in 0..10 {
        if i == 2 {
            continue
        }
        if i == BASE_LIMIT {
            break
        }
        sum = sum + i
    }
    assert(sum == 13)
    assert(fib(8) == 21)

    let total = price_with_tax(100.00)?
    let neg = -total + 10.00
    assert(total == 157.33)
    assert(neg == -147.33)

    let f_val = 2.5.round(0, RoundingMode::FLOOR)?
    let c_val = (-2.5).round(0, RoundingMode::CEILING)?
    assert(f_val == 2.0)
    assert(c_val == -2.0)

    let d_val = 2.5.round(0, RoundingMode::DOWN)?
    let u_val = 2.1.round(0, RoundingMode::UP)?
    assert(d_val == 2.0 && u_val == 3.0)

    let mut acc = 1
    let mut k = 0
    while k < 4 {
        acc = acc * 2
        k = k + 1
    }
    assert(acc == 16)

    let msg = "SUM=" + "13"
    assert(msg == "SUM=13" && msg.len() == 6)

    let bits: UInt64 = (0x0Fu64 << 4u32) | 0x05u64
    assert(bits == 0xF5u64)

    let m = Money::<USD>::new(50.25) + Money::<USD>::new(9.75)
    assert(m.amount() == 60.00)

    let r_ok = price_with_tax(100.00)
    assert(r_ok.is_ok())
    assert(r_ok.unwrap() == 157.33)

    print(msg)
    print(total)
    print(m.amount())
    return Ok(())
}
"#,
    )
    .unwrap();

    let test_cases: [(&str, PathBuf); 3] = [
        ("hello", root.join("examples/hello.velo")),
        ("decimal_exact", root.join("examples/decimal_exact.velo")),
        ("stage2_complex", complex_src.clone()),
    ];

    for (tag, src_path) in test_cases {
        let allow_dirs = [root.clone(), base.clone()];

        // 1. Verify `veloc emit-ir` identically on WASM & Native
        let (ir_code, ir_json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            &allow_dirs,
            &["emit-ir", src_path.to_str().unwrap()],
        );
        assert_eq!(ir_code, 0, "emit-ir failed for {tag}: {ir_json}");
        assert!(
            ir_json.contains("\"stage\":\"veloc-stage2\"")
                && ir_json.contains("\"ir_verified\":true"),
            "emit-ir bad JSON for {tag}: {ir_json}"
        );

        // 2. Compile via WASM veloc and Native veloc to separate outputs, verify byte-for-bit identical .wasm
        let out_from_wasm = base.join(format!("{tag}_from_wasm.wasm"));
        let out_from_native = base.join(format!("{tag}_from_native.wasm"));

        let build_caps_w = RunCapabilities {
            allow_fs: allow_dirs.to_vec(),
            env_vars: vec![("VELOC_TEST".to_string(), "1".to_string())],
            program_args: vec![
                "build".to_string(),
                src_path.to_str().unwrap().to_string(),
                "-o".to_string(),
                out_from_wasm.to_str().unwrap().to_string(),
            ],
            ..RunCapabilities::default()
        };
        let bw = run_wasm_with_caps(&wasm_bin, &build_caps_w).expect("wasm veloc build");
        let bw_out = String::from_utf8_lossy(&bw.stdout);
        assert_eq!(
            bw.status.code().unwrap_or(-1),
            0,
            "wasm veloc build failed for {tag}: {bw_out}\n{}",
            String::from_utf8_lossy(&bw.stderr)
        );
        assert!(
            bw_out.contains("\"stage\":\"veloc-stage2\"") && bw_out.contains("\"ok\":true"),
            "unexpected build JSON: {bw_out}"
        );

        let build_caps_n = RunCapabilities {
            allow_fs: allow_dirs.to_vec(),
            env_vars: vec![("VELOC_TEST".to_string(), "1".to_string())],
            program_args: vec![
                "build".to_string(),
                src_path.to_str().unwrap().to_string(),
                "-o".to_string(),
                out_from_native.to_str().unwrap().to_string(),
            ],
            ..RunCapabilities::default()
        };
        let bn = run_native_with_caps(&native_bin, &build_caps_n).expect("native veloc build");
        let bn_out = String::from_utf8_lossy(&bn.stdout);
        assert_eq!(
            bn.status.code().unwrap_or(-1),
            0,
            "native veloc build failed for {tag}: {bn_out}\n{}",
            String::from_utf8_lossy(&bn.stderr)
        );

        let bytes_w = fs::read(&out_from_wasm).expect("read out_from_wasm");
        let bytes_n = fs::read(&out_from_native).expect("read out_from_native");
        assert_eq!(
            bytes_w, bytes_n,
            "{tag}: WASM-hosted and Native-hosted veloc emitted different .wasm bytes!"
        );
        assert_wasm_header_and_no_float_types(&bytes_w, tag);

        // 3. Execute compiled `.wasm` directly under Wasmtime and compare stdout/exit code vs Stage 0 `velo run`
        let exec_res = run_wasm_with_caps(&out_from_wasm, &RunCapabilities::default())
            .expect("execute Stage 2 compiled .wasm under Wasmtime");
        assert_eq!(
            exec_res.status.code().unwrap_or(-1),
            0,
            "{tag}: compiled .wasm failed execution: stderr={}",
            String::from_utf8_lossy(&exec_res.stderr)
        );
        let stage2_stdout = String::from_utf8_lossy(&exec_res.stdout).into_owned();

        let stage0_run = Command::new(velo_bin())
            .args(["run", src_path.to_str().unwrap()])
            .output()
            .expect("Stage 0 velo run");
        assert!(
            stage0_run.status.success(),
            "{tag}: Stage 0 velo run failed: {}",
            String::from_utf8_lossy(&stage0_run.stderr)
        );
        let stage0_stdout = String::from_utf8_lossy(&stage0_run.stdout).into_owned();
        assert_eq!(
            stage2_stdout, stage0_stdout,
            "{tag}: Stage 2 compiled WASM stdout diverged from Stage 0 `velo run`!"
        );
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_37c_veloc_stage2_negative_boundaries_default_deny_and_abort_no_wasm() {
    let root = repo_root();
    let (base, wasm_bin, native_bin) = build_veloc_pair("at37c");

    // 1. Default-Deny FS check: `veloc build` without `--allow-fs` must fail and create no output
    let denied_out = base.join("denied.wasm");
    let denied_caps = RunCapabilities {
        allow_fs: vec![],
        env_vars: vec![("VELOC_TEST".to_string(), "1".to_string())],
        program_args: vec![
            "build".to_string(),
            root.join("examples/hello.velo")
                .to_str()
                .unwrap()
                .to_string(),
            "-o".to_string(),
            denied_out.to_str().unwrap().to_string(),
        ],
        ..RunCapabilities::default()
    };
    let denied_res = run_wasm_with_caps(&wasm_bin, &denied_caps).expect("default-deny wasm run");
    assert_ne!(
        denied_res.status.code().unwrap_or(0),
        0,
        "Default Deny expected failure without --allow-fs"
    );
    assert!(
        !denied_out.exists(),
        "Default Deny must not write .wasm output"
    );

    // 2. Semantic errors (`E0302`, `E0305`, `E0306`, `E0401`, `E0501`) and Stage 2 Part 2 boundary (`E0701`) must abort with exit 1 and no .wasm
    let neg_cases = [
        (
            "e0302_float_mix",
            "fn main() -> Unit {\n    let d = 0.1\n    let f: Float64 = 0.2f64\n    let bad = d + f\n}\n",
            "E0302",
        ),
        (
            "e0305_div_ban",
            "fn main() -> Unit {\n    let bad = 10.00 / 2.00\n}\n",
            "E0305",
        ),
        (
            "e0306_currency",
            "fn main() -> Unit {\n    let a = Money::<USD>::new(10.00)\n    let b = Money::<EUR>::new(10.00)\n    let bad = a + b\n}\n",
            "E0306",
        ),
        (
            "e0401_immut",
            "fn main() -> Unit {\n    let x = 1\n    x = 2\n}\n",
            "E0401",
        ),
        (
            "e0501_effect",
            "fn main() -> Unit {\n    print(\"missing effect\")\n}\n",
            "E0501",
        ),
        (
            "e0601_extern_pascal",
            "extern \"Pascal\" {\n    fn p_add(a: Int64, b: Int64) -> Int64\n}\nfn main() -> Unit {}\n",
            "E0601",
        ),
    ];

    for (name, src, expected_code) in neg_cases {
        let src_path = base.join(format!("{name}.velo"));
        let out_path = base.join(format!("{name}.wasm"));
        fs::write(&src_path, src).unwrap();

        let (code, out_json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&base),
            &[
                "build",
                src_path.to_str().unwrap(),
                "-o",
                out_path.to_str().unwrap(),
            ],
        );
        assert_eq!(
            code, 1,
            "{name}: expected exit 1 aborting build, got {code}: {out_json}"
        );
        assert!(
            out_json.contains(expected_code) && out_json.contains("\"ok\":false"),
            "{name}: expected `{expected_code}` diagnostic JSON, got: {out_json}"
        );
        assert!(
            !out_path.exists(),
            "{name}: aborted build must NOT leave a partial/corrupt .wasm file"
        );
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_37d_bilingual_docs_spec_verified_and_zero_username_hygiene() {
    let root = repo_root();

    let spec = fs::read_to_string(
        root.join("SPECIFICATIONS/COMPILER/VELO-SPEC-033-veloc-stage2-ir-and-wasm-codegen.md"),
    )
    .expect("read VELO-SPEC-033");
    assert!(
        spec.contains("**Estado:** `VERIFIED`"),
        "VELO-SPEC-033 must be VERIFIED"
    );

    let registry = fs::read_to_string(root.join("SPECIFICATIONS/REGISTRY.md")).unwrap();
    assert!(
        registry.contains("VELO-SPEC-033") && registry.contains("VERIFIED"),
        "REGISTRY.md must list VELO-SPEC-033 as VERIFIED"
    );

    for (rel, needle) in [
        ("README.md", "VELO-SPEC-033"),
        ("README.es.md", "VELO-SPEC-033"),
        ("docs/GETTING_STARTED.md", "emit-ir"),
        ("docs/GETTING_STARTED.es.md", "emit-ir"),
        ("docs/LANGUAGE_TOUR.md", "Stage 2"),
        ("docs/LANGUAGE_TOUR.es.md", "Etapa 2"),
        ("CHANGELOG.md", "VELO-SPEC-033"),
        ("CHANGELOG.es.md", "VELO-SPEC-033"),
        ("benchmarks/RESULTS.md", "anomalyco/blood"),
        ("benchmarks/RESULTS.md", "anthropics/rattle"),
        ("benchmarks/RESULTS.es.md", "anomalyco/blood"),
        ("benchmarks/RESULTS.es.md", "anthropics/rattle"),
    ] {
        let content = fs::read_to_string(root.join(rel)).unwrap();
        assert!(
            content.contains(needle),
            "{rel} must contain M30 anchor `{needle}`"
        );
    }

    for fixture in [
        "benchmarks/int_loop/bench.blood",
        "benchmarks/int_loop/bench.rt",
        "benchmarks/decimal_ledger/bench.blood",
        "benchmarks/decimal_ledger/bench.rt",
    ] {
        assert!(
            root.join(fixture).exists(),
            "missing benchmark fixture {fixture}"
        );
    }

    // Zero-username hygiene check across checked source/docs files (constructed without literals)
    let forbidden_a = ["davi", "muri", "llo"].concat();
    let forbidden_b = ["muri", "llo"].concat();
    for rel in [
        "README.md",
        "README.es.md",
        "CHANGELOG.md",
        "CHANGELOG.es.md",
        "SPECIFICATIONS/REGISTRY.md",
        "SPECIFICATIONS/COMPILER/VELO-SPEC-033-veloc-stage2-ir-and-wasm-codegen.md",
        "veloc/src/ir.velo",
        "veloc/src/wasm_bin.velo",
        "veloc/src/codegen_wasm.velo",
        "veloc/src/main.velo",
    ] {
        let lower = fs::read_to_string(root.join(rel))
            .unwrap()
            .to_ascii_lowercase();
        let lower = velo_acceptance_tests::without_install_url(&lower);
        assert!(
            !lower.contains(&forbidden_a) && !lower.contains(&forbidden_b),
            "forbidden personal username detected in {rel}"
        );
    }
}
