//! Acceptance Tests for M32 (`VELO-SPEC-035` — `veloc` Stage 3 Part 1:
//! Monomorphized Generics & Traits, First-Class Functions & Capturing Closures,
//! `Box<T>` & Recursive ADTs, and `VELO SYSTEMS` (`--profile systems`, `unsafe`,
//! Raw Pointers, `Arena`, `std::crypto`)):
//! - `AT-39a`: Pure-VELO unit test suites (`generics.velo`, `codegen_rt_sys.velo`,
//!   `wasm_bin.velo`, `ir.velo`, `main.velo`) + `veloc` WASM & Native compilation and
//!   execution of `examples/generics_and_traits.velo`, `examples/closures_and_slices.velo`,
//!   and `examples/box_slices_and_hashset.velo` with bit-for-bit `stdout` parity vs
//!   Stage 0 `velo run`, zero float opcodes, and clean `wasi_snapshot_preview1` imports.
//! - `AT-39b`: `VELO SYSTEMS` (`--profile systems`) compilation and execution of
//!   `examples/systems_arena_and_crypto.velo` with bit-for-bit parity vs Stage 0, plus
//!   Default-Deny vs `--allow-random` `std::crypto::random_bytes` verification.
//! - `AT-39c`: Stage 3 negative diagnostics (`E0202`, `E0203`, `E0312`, `E0320`, `E0321`,
//!   `E0323`, `E0324`, `E0401`, `E0501`, `E0502`, `E0503`) and Stage 3 Part 2 `E0701`
//!   explicit boundary (`extern "C"`).
//! - `AT-39d`: True fixed-point self-hosting (`veloc2.wasm == veloc3.wasm`) across all
//!   Stage 3 compiler modules, `veloc2.wasm` compiling Stage 3 generics/closures/`Box<T>`,
//!   `VELO-SPEC-035` `VERIFIED`, `SPECIFICATIONS/REGISTRY.md`, and bilingual EN/ES docs
//!   with zero-username hygiene.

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
    let base = std::env::temp_dir().join(format!("velo_m32_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let wasm_out = base.join("veloc1.wasm");
    let native_out = base.join("veloc1_native");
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
        "failed to build veloc1.wasm:\nstdout={}\nstderr={}",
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
        .expect("build veloc1_native");
    assert!(
        bn.status.success(),
        "failed to build veloc1_native:\nstdout={}\nstderr={}",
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
    let stdlib_dir = repo_root().join("standard_library");
    let caps = RunCapabilities {
        allow_fs: allow_dirs.to_vec(),
        env_vars: vec![
            ("VELOC_TEST".to_string(), "1".to_string()),
            (
                "VELO_STDLIB_DIR".to_string(),
                stdlib_dir.to_str().unwrap().to_string(),
            ),
        ],
        program_args: cli_args.iter().map(|s| s.to_string()).collect(),
        ..RunCapabilities::default()
    };
    let w = run_wasm_with_caps(wasm_bin, &caps).expect("run veloc WASM");
    let n = run_native_with_caps(native_bin, &caps).expect("run veloc native");

    let w_out = String::from_utf8_lossy(&w.stdout).to_string();
    let n_out = String::from_utf8_lossy(&n.stdout).to_string();
    let w_code = w.status.code().unwrap_or(-1);
    let n_code = n.status.code().unwrap_or(-1);

    assert_eq!(
        w_code, n_code,
        "WASM vs Native exit code mismatch for {cli_args:?}\nwasm={w_out}\nnative={n_out}"
    );
    assert_eq!(
        w_out, n_out,
        "WASM vs Native stdout mismatch for {cli_args:?}\nwasm={w_out}\nnative={n_out}"
    );
    (w_code, w_out)
}

fn read_leb_u32(bytes: &[u8], pos: &mut usize) -> u32 {
    let mut res = 0u32;
    let mut shift = 0u32;
    loop {
        let b = bytes[*pos];
        *pos += 1;
        res |= u32::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return res;
        }
        shift += 7;
    }
}

fn read_wasm_name(bytes: &[u8], pos: &mut usize) -> String {
    let len = read_leb_u32(bytes, pos) as usize;
    let s = std::str::from_utf8(&bytes[*pos..*pos + len])
        .unwrap()
        .to_string();
    *pos += len;
    s
}

fn inspect_wasm_imports_and_no_floats(wasm: &[u8], label: &str) -> Vec<String> {
    assert!(wasm.len() >= 8, "{label}: wasm too short");
    assert_eq!(&wasm[..8], &[0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00]);

    let mut imports = Vec::new();
    let mut pos = 8usize;
    let mut saw_type = false;
    let mut saw_code = false;
    while pos < wasm.len() {
        let sec_id = wasm[pos];
        pos += 1;
        let sec_len = read_leb_u32(wasm, &mut pos) as usize;
        let sec_end = pos + sec_len;
        assert!(sec_end <= wasm.len(), "{label}: truncated section {sec_id}");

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
                        "{label}: forbidden float param 0x{vt:02x}"
                    );
                }
                p += pc;
                let rc = read_leb_u32(wasm, &mut p) as usize;
                for &vt in &wasm[p..p + rc] {
                    assert!(
                        vt != 0x7D && vt != 0x7C,
                        "{label}: forbidden float result 0x{vt:02x}"
                    );
                }
                p += rc;
            }
        } else if sec_id == 2 {
            let mut p = pos;
            let cnt = read_leb_u32(wasm, &mut p);
            for _ in 0..cnt {
                let mname = read_wasm_name(wasm, &mut p);
                let fname = read_wasm_name(wasm, &mut p);
                let kind = wasm[p];
                p += 1;
                let _idx = read_leb_u32(wasm, &mut p);
                if kind == 0 {
                    imports.push(format!("{mname}::{fname}"));
                }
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
                        "{label}: forbidden float local 0x{vt:02x}"
                    );
                }
                p = body_end;
            }
        }
        pos = sec_end;
    }

    assert!(saw_type && saw_code, "{label}: missing Type/Code sections");
    imports
}

fn verify_flagship_example_parity(
    base: &Path,
    root: &Path,
    wasm_bin: &Path,
    native_bin: &Path,
    example_rel: &str,
    tag: &str,
    lang_profile: Option<&str>,
) {
    let example_path = root.join(example_rel);
    let out_wasm = base.join(format!("{tag}.wasm"));

    let mut build_args = vec!["build"];
    if let Some(p) = lang_profile {
        build_args.push("--profile");
        build_args.push(p);
    }
    build_args.push(example_path.to_str().unwrap());
    build_args.push("-o");
    build_args.push(out_wasm.to_str().unwrap());

    let (code, json) = run_veloc_both(
        wasm_bin,
        native_bin,
        &[root.to_path_buf(), base.to_path_buf()],
        &build_args,
    );
    assert_eq!(code, 0, "{example_rel}: veloc build failed: {json}");
    assert!(
        json.contains("\"ir_verified\":true") && json.contains("\"ok\":true"),
        "{example_rel}: expected verified IR build JSON, got:\n{json}"
    );

    let wasm_bytes = fs::read(&out_wasm).unwrap();
    let imports = inspect_wasm_imports_and_no_floats(&wasm_bytes, example_rel);
    assert_eq!(
        imports,
        vec![
            "wasi_snapshot_preview1::fd_write".to_string(),
            "wasi_snapshot_preview1::proc_exit".to_string(),
        ],
        "{example_rel}: expected minimal WASI imports, got {imports:?}"
    );

    let s2_exec = run_wasm_with_caps(&out_wasm, &RunCapabilities::default()).unwrap();
    assert!(
        s2_exec.status.success(),
        "{example_rel}: Stage 3 wasm runtime failed: status={:?}\nstderr={}",
        s2_exec.status,
        String::from_utf8_lossy(&s2_exec.stderr)
    );

    let mut s0_args = vec!["run"];
    if let Some(p) = lang_profile {
        s0_args.push("--profile");
        s0_args.push(p);
    }
    s0_args.push(example_path.to_str().unwrap());
    let s0_exec = Command::new(velo_bin()).args(&s0_args).output().unwrap();
    assert!(
        s0_exec.status.success(),
        "{example_rel}: Stage 0 `velo run` failed"
    );

    assert_eq!(
        String::from_utf8_lossy(&s2_exec.stdout),
        String::from_utf8_lossy(&s0_exec.stdout),
        "{example_rel}: Stage 3 output must match Stage 0 `velo run` bit-for-bit"
    );
}

#[test]
fn at_39a_veloc_stage3_generics_closures_and_box_parity() {
    let root = repo_root();

    let fmt = Command::new(velo_bin())
        .args(["fmt", "--check", root.join("veloc/src").to_str().unwrap()])
        .output()
        .expect("velo fmt --check veloc/src");
    assert!(
        fmt.status.success(),
        "velo fmt --check veloc/src failed:\n{}",
        String::from_utf8_lossy(&fmt.stderr)
    );

    for (rel, expected_summary) in [
        ("veloc/src/generics.velo", "1 passed; 0 failed"),
        ("veloc/src/codegen_rt_sys.velo", "1 passed; 0 failed"),
        ("veloc/src/wasm_bin.velo", "1 passed; 0 failed"),
        ("veloc/src/ir.velo", "1 passed; 0 failed"),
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

    let (base, wasm_bin, native_bin) = build_veloc_pair("at39a");

    verify_flagship_example_parity(
        &base,
        &root,
        &wasm_bin,
        &native_bin,
        "examples/generics_and_traits.velo",
        "ex1_generics",
        None,
    );
    verify_flagship_example_parity(
        &base,
        &root,
        &wasm_bin,
        &native_bin,
        "examples/closures_and_slices.velo",
        "ex2_closures",
        None,
    );
    verify_flagship_example_parity(
        &base,
        &root,
        &wasm_bin,
        &native_bin,
        "examples/box_slices_and_hashset.velo",
        "ex3_box",
        None,
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_39b_veloc_stage3_systems_profile_arena_and_crypto_parity() {
    let root = repo_root();
    let (base, wasm_bin, native_bin) = build_veloc_pair("at39b");

    // 1. Flagship `--profile systems` example parity (`unsafe`, raw ptrs, Arena, zeroize, ct_eq, ct_select_*)
    verify_flagship_example_parity(
        &base,
        &root,
        &wasm_bin,
        &native_bin,
        "examples/systems_arena_and_crypto.velo",
        "ex4_systems",
        Some("systems"),
    );

    // 2. `std::crypto::random_bytes` Default-Deny vs `--allow-random` + WASI random_get import
    let rng_src = r#"import std::crypto { random_bytes, ct_eq, zeroize }

fn main() -> Result<Unit, Error> effects [io.stdout, crypto.random] {
    let a = random_bytes(16)?
    let b = random_bytes(16)?
    assert(a.len() == 16 && b.len() == 16)
    assert(!ct_eq(a.as_slice(), b.as_slice()))
    let mut c = random_bytes(4)?
    zeroize(c.as_mut_slice())
    assert(c[0] == 0u8 && c[3] == 0u8)
    print("rng_ok")
    return Ok(())
}
"#;
    let rng_path = base.join("rng_test.velo");
    let rng_wasm = base.join("rng_test.wasm");
    fs::write(&rng_path, rng_src).unwrap();

    let (rc, rj) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        std::slice::from_ref(&base),
        &[
            "build",
            "--profile",
            "systems",
            rng_path.to_str().unwrap(),
            "-o",
            rng_wasm.to_str().unwrap(),
        ],
    );
    assert_eq!(rc, 0, "rng build failed: {rj}");
    let rng_bytes = fs::read(&rng_wasm).unwrap();
    let rng_imports = inspect_wasm_imports_and_no_floats(&rng_bytes, "rng_test.wasm");
    assert!(
        rng_imports.contains(&"wasi_snapshot_preview1::random_get".to_string()),
        "expected demand-driven random_get import: {rng_imports:?}"
    );

    let deny_exec = run_wasm_with_caps(&rng_wasm, &RunCapabilities::default()).unwrap();
    assert!(
        !deny_exec.status.success(),
        "Default-Deny must reject random_bytes without allow_random"
    );

    let allow_caps = RunCapabilities {
        allow_random: true,
        ..RunCapabilities::default()
    };
    let ok_exec = run_wasm_with_caps(&rng_wasm, &allow_caps).unwrap();
    assert!(
        ok_exec.status.success(),
        "allowed random_bytes execution failed: {}",
        String::from_utf8_lossy(&ok_exec.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ok_exec.stdout).trim(), "rng_ok");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_39c_veloc_stage3_negative_diagnostics_and_extern_c_boundary() {
    let (base, wasm_bin, native_bin) = build_veloc_pair("at39c");

    let cases: [(&str, Option<&str>, &str, &str); 12] = [
        (
            "e0202_dup_trait_method",
            None,
            "trait T { fn f(&self) -> Int64\n fn f(&self) -> Int64 }\nfn main() -> Unit {}\n",
            "E0202",
        ),
        (
            "e0322_dup_impl",
            None,
            "trait T { fn f(&self) -> Int64 }\nstruct S { a: Int64 }\nimpl T for S { fn f(&self) -> Int64 { return self.a } }\nimpl T for S { fn f(&self) -> Int64 { return self.a + 1 } }\nfn main() -> Unit {}\n",
            "E0322",
        ),
        (
            "e0203_unknown_trait",
            None,
            "struct S { a: Int64 }\nimpl NoSuchTrait for S { fn f(&self) -> Int64 { return 1 } }\nfn main() -> Unit {}\n",
            "E0203",
        ),
        (
            "e0320_missing_trait_method",
            None,
            "trait T { fn f(&self) -> Int64\n fn g(&self) -> Int64 }\nstruct S { a: Int64 }\nimpl T for S { fn f(&self) -> Int64 { return self.a } }\nfn main() -> Unit {}\n",
            "E0320",
        ),
        (
            "e0321_bad_impl_sig",
            None,
            "trait T { fn f(&self, x: Int64) -> Decimal }\nstruct S { a: Int64 }\nimpl T for S { fn f(&self) -> Int64 { return self.a } }\nfn main() -> Unit {}\n",
            "E0321",
        ),
        (
            "e0323_unsatisfied_bound",
            None,
            "trait Valued { fn value(&self) -> Decimal }\nfn take<T: Valued>(x: &T) -> Decimal { return x.value() }\nfn main() -> Unit {\n    let n = 42\n    let _ = take(&n)\n}\n",
            "E0323",
        ),
        (
            "e0324_cannot_infer",
            None,
            "fn zero_id<T>(x: Int64) -> Int64 { return x }\nfn main() -> Unit {\n    let _ = zero_id(1)\n}\n",
            "E0324",
        ),
        (
            "e0312_closure_ref_capture",
            None,
            "fn main() -> Unit {\n    let x = 10\n    let r = &x\n    let f = |y: Int64| -> Int64 { return *r + y }\n    let _ = f(1)\n}\n",
            "E0312",
        ),
        (
            "e0501_closure_effect_violation",
            None,
            "fn apply(f: fn(Int64) -> Int64) -> Int64 { return f(5) }\nfn main() -> Unit effects [io.stdout] {\n    let _ = apply(|x: Int64| -> Int64 { print(x); return x })\n}\n",
            "E0501",
        ),
        (
            "e0502_sys_unsafe_requires_systems",
            None,
            "fn main() -> Unit effects [sys.unsafe] {}\n",
            "E0502",
        ),
        (
            "e0502_unsafe_block_requires_systems",
            None,
            "fn main() -> Unit effects [sys.unsafe] {\n    unsafe { let _ = 1 }\n}\n",
            "E0502",
        ),
        (
            "e0601_extern_pascal_abi",
            None,
            "extern \"Pascal\" {\n    fn p_add(a: Int64, b: Int64) -> Int64\n}\nfn main() -> Unit {}\n",
            "E0601",
        ),
    ];

    for (name, prof, src, expected_code) in cases {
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

        let (code, out_json) =
            run_veloc_both(&wasm_bin, &native_bin, std::slice::from_ref(&base), &args);
        assert_eq!(code, 1, "{name}: expected exit 1, got {out_json}");
        assert!(
            out_json.contains(expected_code),
            "{name}: expected {expected_code}, got:\n{out_json}"
        );
        assert!(!w.exists(), "{name}: aborted build must not emit wasm");
    }

    // E0503 inside `--profile systems` without `unsafe { ... }` block, and E0401 on `*const` write
    let ptr_src = r#"fn main() -> Unit effects [sys.unsafe] {
    let mut nums = [10, 20]
    let cp: *const Int64 = nums.as_ptr()
    let mp: *mut Int64 = nums.as_mut_ptr()
    let _ = cp.read()
    unsafe {
        cp.write(99)
    }
    let _ = mp.is_null()
}
"#;
    let ptr_path = base.join("ptr_neg.velo");
    let ptr_wasm = base.join("ptr_neg.wasm");
    fs::write(&ptr_path, ptr_src).unwrap();
    let (pcode, pjson) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        std::slice::from_ref(&base),
        &[
            "build",
            "--profile",
            "systems",
            ptr_path.to_str().unwrap(),
            "-o",
            ptr_wasm.to_str().unwrap(),
        ],
    );
    assert_eq!(pcode, 1);
    assert!(pjson.contains("E0503") && pjson.contains("E0401"), "got:\n{pjson}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_39d_veloc_stage3_fixed_point_self_hosting_and_docs() {
    let root = repo_root();
    let (base, veloc1_wasm, veloc1_native) = build_veloc_pair("at39d");
    let main_entry = root.join("veloc/src/main.velo");
    let veloc2_wasm = base.join("veloc2.wasm");
    let veloc2_from_wasm = base.join("veloc2_from_wasm.wasm");
    let veloc3_wasm = base.join("veloc3.wasm");

    let cli_caps = |dirs: Vec<PathBuf>, args: Vec<String>| RunCapabilities {
        allow_fs: dirs,
        env_vars: vec![("VELOC_RUN".to_string(), "1".to_string())],
        program_args: args,
        ..RunCapabilities::default()
    };

    let b2_native = run_native_with_caps(
        &veloc1_native,
        &cli_caps(
            vec![root.clone(), base.clone()],
            vec![
                "build".to_string(),
                main_entry.to_str().unwrap().to_string(),
                "-o".to_string(),
                veloc2_wasm.to_str().unwrap().to_string(),
            ],
        ),
    )
    .unwrap();
    assert!(
        b2_native.status.success(),
        "veloc1_native failed:\n{}",
        String::from_utf8_lossy(&b2_native.stderr)
    );

    let b2_wasm = run_wasm_with_caps(
        &veloc1_wasm,
        &cli_caps(
            vec![root.clone(), base.clone()],
            vec![
                "build".to_string(),
                main_entry.to_str().unwrap().to_string(),
                "-o".to_string(),
                veloc2_from_wasm.to_str().unwrap().to_string(),
            ],
        ),
    )
    .unwrap();
    assert!(b2_wasm.status.success());

    let bytes2 = fs::read(&veloc2_wasm).unwrap();
    let bytes2_w = fs::read(&veloc2_from_wasm).unwrap();
    let _ = inspect_wasm_imports_and_no_floats(&bytes2, "veloc2.wasm");
    assert_eq!(bytes2, bytes2_w, "native vs WASM self-build mismatch");

    let b3 = run_wasm_with_caps(
        &veloc2_wasm,
        &cli_caps(
            vec![root.clone(), base.clone()],
            vec![
                "build".to_string(),
                main_entry.to_str().unwrap().to_string(),
                "-o".to_string(),
                veloc3_wasm.to_str().unwrap().to_string(),
            ],
        ),
    )
    .unwrap();
    assert!(
        b3.status.success(),
        "veloc2.wasm failed to compile veloc3.wasm:\n{}",
        String::from_utf8_lossy(&b3.stderr)
    );
    let bytes3 = fs::read(&veloc3_wasm).unwrap();
    assert_eq!(bytes2, bytes3, "Stage 3 fixed point failed: veloc2 != veloc3");

    // Stage 3 `veloc3.wasm` compiles & runs a generic + closure + Box<T> program
    let s3_prog = base.join("stage3_gen3.velo");
    let s3_wasm = base.join("stage3_gen3.wasm");
    fs::write(
        &s3_prog,
        "trait Priced { fn price(&self) -> Decimal }\nimpl Priced for Decimal { fn price(&self) -> Decimal { return *self } }\nfn total_boxed<T: Priced>(b: &Box<T>, f: fn(Decimal) -> Decimal) -> Decimal { return f(b.as_ref().price()) }\nfn main() -> Unit effects [io.stdout] {\n    let b = Box::new(10.00)\n    let tax = 0.18\n    let out = total_boxed::<Decimal>(&b, |x: Decimal| -> Decimal { return x * (1.00 + tax) })\n    assert(out == 11.8000)\n    print(out)\n}\n",
    )
    .unwrap();
    let g3_build = run_wasm_with_caps(
        &veloc3_wasm,
        &cli_caps(
            vec![base.clone()],
            vec![
                "build".to_string(),
                s3_prog.to_str().unwrap().to_string(),
                "-o".to_string(),
                s3_wasm.to_str().unwrap().to_string(),
            ],
        ),
    )
    .unwrap();
    assert!(
        g3_build.status.success(),
        "veloc3 Stage 3 build failed: {}\n{}",
        String::from_utf8_lossy(&g3_build.stdout),
        String::from_utf8_lossy(&g3_build.stderr)
    );
    let g3_run = run_wasm_with_caps(&s3_wasm, &RunCapabilities::default()).unwrap();
    assert!(g3_run.status.success());
    assert_eq!(String::from_utf8_lossy(&g3_run.stdout).trim(), "11.8000");

    // Verify specs & bilingual docs
    let spec = fs::read_to_string(
        root.join("SPECIFICATIONS/COMPILER/VELO-SPEC-035-veloc-stage3-generics-closures-systems.md"),
    )
    .expect("read VELO-SPEC-035");
    assert!(
        spec.contains("**Estado:** `VERIFIED`"),
        "VELO-SPEC-035 must be VERIFIED"
    );
    let registry = fs::read_to_string(root.join("SPECIFICATIONS/REGISTRY.md")).unwrap();
    assert!(
        registry.contains("VELO-SPEC-035") && registry.contains("VERIFIED"),
        "REGISTRY.md must list VELO-SPEC-035 as VERIFIED"
    );
    for (rel, needle) in [
        ("README.md", "VELO-SPEC-035"),
        ("README.es.md", "VELO-SPEC-035"),
        ("docs/GETTING_STARTED.md", "VELO-SPEC-035"),
        ("docs/GETTING_STARTED.es.md", "VELO-SPEC-035"),
        ("docs/LANGUAGE_TOUR.md", "VELO-SPEC-035"),
        ("docs/LANGUAGE_TOUR.es.md", "VELO-SPEC-035"),
        ("CHANGELOG.md", "VELO-SPEC-035"),
        ("CHANGELOG.es.md", "VELO-SPEC-035"),
    ] {
        let content = fs::read_to_string(root.join(rel)).unwrap();
        assert!(
            content.contains(needle),
            "{rel} must contain M32 anchor `{needle}`"
        );
    }

    let forbidden_a = ["davi", "muri", "llo"].concat();
    let forbidden_b = ["muri", "llo"].concat();
    for rel in [
        "README.md",
        "README.es.md",
        "docs/GETTING_STARTED.md",
        "docs/GETTING_STARTED.es.md",
        "docs/LANGUAGE_TOUR.md",
        "docs/LANGUAGE_TOUR.es.md",
        "CHANGELOG.md",
        "CHANGELOG.es.md",
        "SPECIFICATIONS/REGISTRY.md",
        "SPECIFICATIONS/COMPILER/VELO-SPEC-035-veloc-stage3-generics-closures-systems.md",
        "veloc/src/generics.velo",
        "veloc/src/codegen_rt_sys.velo",
        "veloc/src/checker.velo",
        "veloc/src/ir.velo",
        "veloc/src/wasm_bin.velo",
        "veloc/src/codegen_rt_wasi.velo",
        "veloc/src/codegen_wasm.velo",
        "veloc/src/main.velo",
        "tests/integration/veloc_stage3_acceptance.rs",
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

    let _ = fs::remove_dir_all(&base);
}
