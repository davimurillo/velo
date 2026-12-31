//! Acceptance Tests for M33 (`VELO-SPEC-036` — `veloc` Stage 3 Part 2:
//! `extern "C"` FFI Imports & Unmangled Exports, Structured Concurrency
//! (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`), and Pure-VELO `std::*` Loading):
//! - `AT-40a`: Pure-VELO unit test suites (`codegen_rt_task.velo`, `ir.velo`, `main.velo`)
//!   and `veloc` compilation & execution of `examples/structured_concurrency.velo` with
//!   bit-for-bit `stdout` parity vs Stage 0 `velo run`, plus `TaskGroup::collect_all()`,
//!   `TaskGroup::cancel()`, `CancelToken.is_cancelled()`, `Error::task_cancelled()`,
//!   `Error::task_failed()`, and `Error` equality.
//! - `AT-40b`: `extern "C"` FFI (`examples/interop/c_calls.velo` under `--profile systems`
//!   and `examples/interop/level2_exports.velo`) emitting valid `"env"` imports and
//!   unmangled C-ABI exports.
//! - `AT-40c`: Negative diagnostics (`E0601`, `E0602`, `E0501` for `ffi.unsafe` and
//!   `concurrency.task`, `E0502` for `ffi.unsafe` outside `--profile systems`).
//! - `AT-40d`: True fixed-point self-hosting (`veloc2.wasm == veloc3.wasm`), `veloc2.wasm`
//!   compiling `examples/structured_concurrency.velo`, `VELO-SPEC-036` `VERIFIED`,
//!   `SPECIFICATIONS/REGISTRY.md`, and bilingual EN/ES docs with zero-username hygiene.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use velo_driver::{RunCapabilities, run_wasm_with_caps};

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

fn build_veloc_wasm(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("velo_m33_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let wasm_out = base.join("veloc1.wasm");
    let entry = repo_root().join("veloc/src/main.velo");

    let bw = Command::new(velo_bin())
        .args([
            "build",
            entry.to_str().unwrap(),
            "-o",
            wasm_out.to_str().unwrap(),
        ])
        .output()
        .expect("build veloc1.wasm");
    assert!(
        bw.status.success(),
        "failed to build veloc1.wasm: {}",
        String::from_utf8_lossy(&bw.stderr)
    );
    (base, wasm_out)
}

fn run_veloc_wasm(wasm_bin: &Path, extra_dirs: &[PathBuf], args: &[&str]) -> (i32, String) {
    let stdlib_dir = repo_root().join("standard_library");
    let mut allow_fs = vec![repo_root()];
    allow_fs.extend(extra_dirs.iter().cloned());
    let caps = RunCapabilities {
        allow_fs,
        env_vars: vec![(
            "VELO_STDLIB_DIR".to_string(),
            stdlib_dir.to_str().unwrap().to_string(),
        )],
        program_args: args.iter().map(|s| (*s).to_string()).collect(),
        ..RunCapabilities::default()
    };
    let res = run_wasm_with_caps(wasm_bin, &caps).expect("execute veloc1.wasm");
    let code = res.status.code().unwrap_or(1);
    let out = format!(
        "{}{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    (code, out)
}

fn run_velo_stage0(args: &[&str]) -> (i32, String) {
    let out = Command::new(velo_bin())
        .args(args)
        .current_dir(repo_root())
        .output()
        .expect("run stage0 velo");
    (
        out.status.code().unwrap_or(1),
        String::from_utf8_lossy(&out.stdout).to_string(),
    )
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn at_40a_structured_concurrency_parity_and_unit_tests() {
    let root = repo_root();
    for unit_file in [
        "veloc/src/codegen_rt_task.velo",
        "veloc/src/ir.velo",
        "veloc/src/main.velo",
    ] {
        let out = Command::new(velo_bin())
            .args(["test", root.join(unit_file).to_str().unwrap()])
            .current_dir(&root)
            .output()
            .expect("velo test");
        assert!(
            out.status.success(),
            "unit tests failed for {unit_file}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let (base, veloc_wasm) = build_veloc_wasm("at40a");
    let sc_example = root.join("examples/structured_concurrency.velo");
    let sc_wasm = base.join("sc.wasm");
    let (bc, bjson) = run_veloc_wasm(
        &veloc_wasm,
        std::slice::from_ref(&base),
        &["build", sc_example.to_str().unwrap(), "-o", sc_wasm.to_str().unwrap()],
    );
    assert_eq!(bc, 0, "veloc build structured_concurrency failed: {bjson}");
    assert!(bjson.contains("\"ir_verified\":true"), "{bjson}");

    let (_, s0_out) = run_velo_stage0(&["run", sc_example.to_str().unwrap()]);
    let sc_res = run_wasm_with_caps(&sc_wasm, &RunCapabilities::default()).unwrap();
    assert!(sc_res.status.success(), "sc.wasm runtime failed");
    assert_eq!(
        String::from_utf8_lossy(&sc_res.stdout),
        s0_out,
        "structured_concurrency stdout must match Stage 0 bit-for-bit"
    );

    let extra_src = base.join("collect_all_and_errors.velo");
    let extra_wasm = base.join("collect_all_and_errors.wasm");
    fs::write(
        &extra_src,
        r#"fn main() -> Unit effects [io.stdout, concurrency.task] {
    let mut g = TaskGroup::<Int64>::collect_all()
    g.spawn(|tok| {
        if tok.is_cancelled() {
            return Err(Error::task_cancelled())
        }
        return Err(Error::task_failed())
    })
    g.spawn(|tok| {
        if tok.is_cancelled() {
            return Err(Error::task_cancelled())
        }
        return Ok(42)
    })
    assert(g.len() == 2)
    g.cancel()
    let rep = g.run()
    assert(rep.policy_name() == "collect_all")
    assert(rep.cancelled_count() == 2)
    assert(rep.primary_error().unwrap() == Error::task_cancelled())
    assert(Error::task_cancelled() != Error::task_failed())
    print(rep.cancelled_count())
}
"#,
    )
    .unwrap();
    let (ec, ejson) = run_veloc_wasm(
        &veloc_wasm,
        std::slice::from_ref(&base),
        &["build", extra_src.to_str().unwrap(), "-o", extra_wasm.to_str().unwrap()],
    );
    assert_eq!(ec, 0, "collect_all build failed: {ejson}");
    let erun = run_wasm_with_caps(&extra_wasm, &RunCapabilities::default()).unwrap();
    assert!(erun.status.success());
    assert_eq!(String::from_utf8_lossy(&erun.stdout).trim(), "2");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_40b_extern_c_ffi_imports_and_exports() {
    let root = repo_root();
    let (base, veloc_wasm) = build_veloc_wasm("at40b");

    let cc_example = root.join("examples/interop/c_calls.velo");
    let cc_wasm = base.join("c_calls.wasm");
    let (cc, cc_json) = run_veloc_wasm(
        &veloc_wasm,
        std::slice::from_ref(&base),
        &[
            "build",
            "--profile",
            "systems",
            cc_example.to_str().unwrap(),
            "-o",
            cc_wasm.to_str().unwrap(),
        ],
    );
    assert_eq!(cc, 0, "c_calls build failed: {cc_json}");
    assert!(cc_json.contains("\"ir_verified\":true"), "{cc_json}");
    let cc_bytes = fs::read(&cc_wasm).unwrap();
    assert!(contains_bytes(&cc_bytes, b"env"), "expected env import module");
    assert!(
        contains_bytes(&cc_bytes, b"c_apply_bps_fee"),
        "expected c_apply_bps_fee import"
    );
    assert!(
        contains_bytes(&cc_bytes, b"c_record_audit_code"),
        "expected c_record_audit_code import"
    );

    let l2_example = root.join("examples/interop/level2_exports.velo");
    let l2_wasm = base.join("level2_exports.wasm");
    let (lc, l2_json) = run_veloc_wasm(
        &veloc_wasm,
        std::slice::from_ref(&base),
        &["build", l2_example.to_str().unwrap(), "-o", l2_wasm.to_str().unwrap()],
    );
    assert_eq!(lc, 0, "level2_exports build failed: {l2_json}");
    assert!(l2_json.contains("\"ir_verified\":true"), "{l2_json}");
    let l2_bytes = fs::read(&l2_wasm).unwrap();
    assert!(
        contains_bytes(&l2_bytes, b"velo_add_exact_decimal"),
        "expected unmangled export velo_add_exact_decimal"
    );
    assert!(
        contains_bytes(&l2_bytes, b"velo_price_line"),
        "expected unmangled export velo_price_line"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_40c_stage3_part2_negative_diagnostics() {
    let (base, veloc_wasm) = build_veloc_wasm("at40c");
    let cases = [
        (
            "e0601_abi",
            None,
            "extern \"Pascal\" {\n    fn p_add(a: Int64, b: Int64) -> Int64\n}\nfn main() -> Unit {}\n",
            "E0601",
        ),
        (
            "e0602_ffi_type",
            Some("systems"),
            "extern \"C\" {\n    fn c_bad(s: String) -> Unit\n}\nfn main() -> Unit {}\n",
            "E0602",
        ),
        (
            "e0501_ffi_effect",
            Some("systems"),
            "extern \"C\" {\n    fn c_inc(x: Int64) -> Int64\n}\nfn main() -> Unit {\n    unsafe { let _ = c_inc(1) }\n}\n",
            "E0501",
        ),
        (
            "e0502_ffi_systems_profile",
            None,
            "fn main() -> Unit effects [ffi.unsafe] {}\n",
            "E0502",
        ),
        (
            "e0501_concurrency_effect",
            None,
            "fn main() -> Unit {\n    let _ = TaskGroup::<Int64>::new()\n}\n",
            "E0501",
        ),
    ];

    for (name, prof, src, expected) in cases {
        let p = base.join(format!("{name}.velo"));
        let w = base.join(format!("{name}.wasm"));
        fs::write(&p, src).unwrap();
        let mut args = vec!["build"];
        if let Some(pr) = prof {
            args.push("--profile");
            args.push(pr);
        }
        args.push(p.to_str().unwrap());
        args.push("-o");
        args.push(w.to_str().unwrap());
        let (code, json) = run_veloc_wasm(&veloc_wasm, std::slice::from_ref(&base), &args);
        assert_eq!(code, 1, "{name}: expected build failure, got {json}");
        assert!(json.contains(expected), "{name}: expected {expected}, got {json}");
        assert!(!w.exists(), "{name}: aborted build must not emit wasm");
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_40d_fixed_point_self_hosting_and_docs_hygiene() {
    let root = repo_root();
    let (base, veloc1_wasm) = build_veloc_wasm("at40d");
    let main_entry = root.join("veloc/src/main.velo");
    let veloc2 = base.join("veloc2.wasm");
    let veloc3 = base.join("veloc3.wasm");

    let (c2, j2) = run_veloc_wasm(
        &veloc1_wasm,
        std::slice::from_ref(&base),
        &["build", main_entry.to_str().unwrap(), "-o", veloc2.to_str().unwrap()],
    );
    assert_eq!(c2, 0, "veloc1 -> veloc2 failed: {j2}");

    let (c3, j3) = run_veloc_wasm(
        &veloc2,
        std::slice::from_ref(&base),
        &["build", main_entry.to_str().unwrap(), "-o", veloc3.to_str().unwrap()],
    );
    assert_eq!(c3, 0, "veloc2 -> veloc3 failed: {j3}");
    assert_eq!(
        fs::read(&veloc2).unwrap(),
        fs::read(&veloc3).unwrap(),
        "Fixed-point self-hosting failed: veloc2.wasm != veloc3.wasm"
    );

    let sc_wasm = base.join("sc2.wasm");
    let (cs, js) = run_veloc_wasm(
        &veloc2,
        std::slice::from_ref(&base),
        &[
            "build",
            root.join("examples/structured_concurrency.velo").to_str().unwrap(),
            "-o",
            sc_wasm.to_str().unwrap(),
        ],
    );
    assert_eq!(cs, 0, "veloc2 failed on structured_concurrency: {js}");

    let spec_path = root.join("SPECIFICATIONS/COMPILER/VELO-SPEC-036-veloc-stage3-part2-ffi-and-concurrency.md");
    let spec_txt = fs::read_to_string(&spec_path).unwrap();
    assert!(spec_txt.contains("VERIFIED"), "VELO-SPEC-036 must be VERIFIED");

    for doc_rel in [
        "SPECIFICATIONS/REGISTRY.md",
        "CHANGELOG.md",
        "CHANGELOG.es.md",
        "README.md",
        "README.es.md",
        "docs/GETTING_STARTED.md",
        "docs/GETTING_STARTED.es.md",
        "docs/LANGUAGE_TOUR.md",
        "docs/LANGUAGE_TOUR.es.md",
    ] {
        let content = fs::read_to_string(root.join(doc_rel)).unwrap();
        let content = velo_acceptance_tests::without_install_url(&content);
        assert!(
            !content.contains("/Users/") && !content.contains("davimurillo"),
            "{doc_rel} must not contain personal username paths"
        );
    }

    let _ = fs::remove_dir_all(&base);
}
