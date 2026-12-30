//! Acceptance Tests for M31 (`VELO-SPEC-034` — `veloc` Stage 2 Part 2:
//! Composites, Fixed-Width Integers, Collections, Modular WASI Preview 1,
//! Multi-Module Lowering, Pure-VELO `std::hash`, and Fixed-Point Self-Hosting):
//! - `AT-38a`: `velo fmt --check veloc/src`, pure-VELO unit test suites (`ir.velo`, `wasm_bin.velo`,
//!   `main.velo`), `self-check`, and `veloc check` across ALL 13 `veloc/src/*.velo` modules
//!   comparing WASM vs Native determinism.
//! - `AT-38b`: `veloc build` compilation & execution of composite programs (`struct`/`impl`, `enum`/`match`,
//!   `Tuple`, `Option`, `Vec`, `Bytes`, `&[T]`/`&mut [T]`, `HashMap`, `HashSet`, `String` methods,
//!   fixed-width ints, wrapping/rotate/casts, `std::hash::sha256_hex`, `std::fs`, `std::io`, `std::env`,
//!   local imports), verifying exact `stdout`/`stderr` parity vs Stage 0 `velo run`, modular WASI
//!   imports, Default-Deny enforcement, runtime overflow/None traps, and Stage 3 `E0701` boundaries.
//! - `AT-38c`: True fixed-point self-hosting (`veloc` compiles `veloc/src/main.velo` -> `veloc2.wasm`,
//!   which executes under Wasmtime to compile `veloc3.wasm` bit-for-bit identically:
//!   `sha256(veloc2.wasm) == sha256(veloc3.wasm)`).
//! - `AT-38d`: `VELO-SPEC-034` `VERIFIED`, `SPECIFICATIONS/REGISTRY.md`, bilingual EN/ES docs,
//!   and zero-username hygiene.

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
    let base = std::env::temp_dir().join(format!("velo_m31_{tag}_{}", std::process::id()));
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

    let w = run_wasm_with_caps(wasm_bin, &caps).expect("run veloc1.wasm");
    let n = run_native_with_caps(native_bin, &caps).expect("run veloc1_native");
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

fn read_wasm_name(bytes: &[u8], pos: &mut usize) -> String {
    let len = read_leb_u32(bytes, pos) as usize;
    let s = String::from_utf8_lossy(&bytes[*pos..*pos + len]).into_owned();
    *pos += len;
    s
}

fn inspect_wasm_imports_and_no_floats(wasm: &[u8], label: &str) -> Vec<String> {
    assert!(wasm.len() >= 16, "{label}: generated wasm too small");
    assert_eq!(
        &wasm[0..8],
        &[0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00],
        "{label}: invalid WebAssembly 1.0 magic/version header"
    );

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

#[test]
fn at_38a_veloc_stage2_all_13_modules_fmt_and_pure_tests() {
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

    let (base, wasm_bin, native_bin) = build_veloc_pair("at38a");
    let (sc_code, sc_json) = run_veloc_both(&wasm_bin, &native_bin, &[], &["self-check"]);
    assert_eq!(sc_code, 0, "self-check failed: {sc_json}");
    assert!(sc_json.contains("\"ok\":true") && sc_json.contains("\"stage2_ir_verified\":true"));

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
        "veloc/src/codegen_rt_col.velo",
        "veloc/src/codegen_rt_wasi.velo",
        "veloc/src/codegen_wasm.velo",
        "veloc/src/main.velo",
    ];
    for rel in modules {
        let full = root.join(rel);
        let (code, json) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&root),
            &["check", full.to_str().unwrap()],
        );
        assert_eq!(code, 0, "veloc check failed on {rel}: {json}");
        assert!(json.contains("\"ok\":true") && json.contains("\"error_count\":0"));
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_38b_veloc_stage2_composites_collections_wasi_std_hash_and_default_deny() {
    let root = repo_root();
    let (base, wasm_bin, native_bin) = build_veloc_pair("at38b");

    // 1. Local transitive module dependency + pure compute + composites + collections + std::hash
    let util_src = r#"pub struct Point {
    pub x: Int64,
    pub y: Int64,
}

impl Point {
    pub fn sum(&self) -> Int64 {
        return self.x + self.y
    }

    pub fn shift(&mut self, dx: Int64, dy: Int64) -> Unit {
        self.x = self.x + dx
        self.y = self.y + dy
    }
}

pub enum Op {
    Lit(Int64),
    Add(Int64, Int64),
}

pub fn eval_op(op: Op) -> Int64 {
    match op {
        Op::Lit(v) => { return v },
        Op::Add(a, b) => { return a + b },
    }
}
"#;
    fs::write(base.join("util_m31.velo"), util_src).unwrap();

    let compute_src = r#"import util_m31 { Point, Op, eval_op }
import std::hash { sha256_hex }

fn sum_slice(xs: &[Int32]) -> Int32 {
    let mut acc = 0i32
    for x in xs {
        acc = acc + x
    }
    return acc
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // Structs, nominal field order & &mut self impl + Enum/Match
    let mut p = Point { y: 30, x: 10 }
    p.shift(2, 5)
    assert(p.sum() == 47)
    assert(eval_op(Op::Add(19, 23)) == 42)
    print(p.sum())

    // Fixed-width ints, wrapping, bitwise rotations, try_from
    let a: Int8 = -10i8
    let b: UInt8 = 250u8
    assert(a + 15i8 == 5i8)
    assert(b.wrapping_add(10u8) == 4u8)
    assert((0x81u8).rotate_left(1u32) == 3u8)
    assert((0x12345678u32).rotate_right(8u32) == 0x78123456u32)
    assert(Int8::try_from_i64(200).is_err())
    assert(Int16::try_from_i64(-300).unwrap() == -300i16)
    print((0x12345678u32).rotate_right(8u32))

    // Tuple + exact decimal + Vec + &[Int32] + Bytes + String parsing/methods
    let pair = ("ok", 0.1 + 0.2)
    assert(pair.0 == "ok")
    assert(pair.1 == 0.3)
    let mut nums = [10i32, 20i32, 30i32]
    nums.swap(0, 2)
    print(sum_slice(nums.as_slice()))

    let parts = "  alpha,beta  ".trim().split(",")
    assert(parts.len() == 2)
    assert(parts[1].to_upper() == "BETA")
    let parsed_d = Decimal::parse("12.34").unwrap()
    assert(parsed_d + 0.01 == 12.35)
    assert(Int64::parse("-77").unwrap() == -77)
    print(parsed_d + 0.01)

    let mut raw = Bytes::new()
    raw.push(65u8)
    raw.push(67u8)
    raw.push(66u8)
    raw.swap(1, 2)
    assert(String::from_utf8(raw).unwrap() == "ABC")

    // HashMap + HashSet + Option
    let mut hm = HashMap::<String, Int64>::new()
    hm.insert("k1", 10)
    hm.insert("k2", 20)
    hm.insert("k1", 99)
    assert(hm.len() == 2)
    assert(hm.get("k1").unwrap_or(0) == 99)
    assert(hm.remove("k2").unwrap() == 20)
    assert(!hm.contains_key("k2"))
    let keys = hm.keys()
    assert(keys.len() == 1 && keys[0] == "k1")

    let mut hs = HashSet::<Int32>::new()
    assert(hs.insert(7i32))
    assert(!hs.insert(7i32))
    assert(hs.contains(7i32))
    assert(hs.remove(7i32))
    assert(hs.is_empty())

    // Pure-VELO std::hash::sha256_hex
    let msg = "abc"
    print(sha256_hex(&msg))
    return Ok(())
}
"#;
    let compute_path = base.join("compute_m31.velo");
    let compute_wasm = base.join("compute_m31.wasm");
    fs::write(&compute_path, compute_src).unwrap();

    let (c_code, c_json) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        &[root.clone(), base.clone()],
        &[
            "build",
            compute_path.to_str().unwrap(),
            "-o",
            compute_wasm.to_str().unwrap(),
        ],
    );
    assert_eq!(c_code, 0, "compute build failed: {c_json}");
    assert!(c_json.contains("\"ir_verified\":true"));

    let c_bytes = fs::read(&compute_wasm).unwrap();
    let c_imports = inspect_wasm_imports_and_no_floats(&c_bytes, "compute_m31.wasm");
    assert_eq!(
        c_imports,
        vec![
            "wasi_snapshot_preview1::fd_write".to_string(),
            "wasi_snapshot_preview1::proc_exit".to_string(),
        ],
        "pure compute module must ONLY import baseline WASI fd_write + proc_exit: {c_imports:?}"
    );

    let s2_compute = run_wasm_with_caps(&compute_wasm, &RunCapabilities::default()).unwrap();
    assert!(s2_compute.status.success());
    let s0_compute = Command::new(velo_bin())
        .args(["run", compute_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(s0_compute.status.success());
    assert_eq!(
        String::from_utf8_lossy(&s2_compute.stdout),
        String::from_utf8_lossy(&s0_compute.stdout),
        "Stage 2 compute output must match Stage 0 `velo run`"
    );

    // 2. Modular WASI Preview 1 OS/FS/Env/IO + Default-Deny & Anti-Traversal parity
    let sandbox_dir = base.join("sandbox");
    fs::create_dir_all(&sandbox_dir).unwrap();
    let sandbox_str = sandbox_dir.to_str().unwrap();
    let wasi_src = format!(
        r#"import std::fs {{ write_bytes, read_bytes, exists, read_to_string }}
import std::io {{ eprint }}
import std::env {{ args, var }}

fn main() -> Result<Unit, Error> effects [io.stdout, io.stderr, fs.read, fs.write, env.read] {{
    let dir_out = "{sandbox_str}"
    let out_file = dir_out + "/m31_wasi_io.bin"
    let mut payload = Bytes::new()
    payload.push(86u8)
    payload.push(69u8)
    payload.push(76u8)
    payload.push(79u8)
    write_bytes(out_file + "", payload.as_slice()).unwrap()
    assert(exists(out_file + "").unwrap())
    let rb = read_bytes(out_file + "").unwrap()
    assert(rb.len() == 4 && rb[0] == 86u8 && rb[3] == 79u8)
    print(read_to_string(out_file + "").unwrap())

    match read_to_string(dir_out + "/../escape.txt") {{
        Ok(_) => {{ print("TRAVERSAL:UNEXPECTED") }},
        Err(_) => {{ print("TRAVERSAL:DENIED") }},
    }}
    match args() {{
        Ok(a) => {{ print("ARGS:" + if a.len() >= 1 {{ a[0] }} else {{ "EMPTY" }}) }},
        Err(_) => {{ print("ARGS:DENIED") }},
    }}
    match var("VELO_M31_SECRET") {{
        Ok(v) => {{ print("ENV:" + v) }},
        Err(_) => {{ print("ENV:DENIED") }},
    }}
    eprint("wasi_stderr_ok")
    return Ok(())
}}
"#
    );
    let wasi_path = base.join("wasi_m31.velo");
    let wasi_wasm = base.join("wasi_m31.wasm");
    fs::write(&wasi_path, wasi_src).unwrap();

    let (w_code, w_json) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        &[root.clone(), base.clone()],
        &[
            "build",
            wasi_path.to_str().unwrap(),
            "-o",
            wasi_wasm.to_str().unwrap(),
        ],
    );
    assert_eq!(w_code, 0, "wasi build failed: {w_json}");

    let w_bytes = fs::read(&wasi_wasm).unwrap();
    let w_imports = inspect_wasm_imports_and_no_floats(&w_bytes, "wasi_m31.wasm");
    for req in [
        "wasi_snapshot_preview1::fd_read",
        "wasi_snapshot_preview1::path_open",
        "wasi_snapshot_preview1::args_get",
        "wasi_snapshot_preview1::environ_get",
    ] {
        assert!(
            w_imports.iter().any(|x| x == req),
            "expected modular WASI import `{req}`, got {w_imports:?}"
        );
    }

    // Without `--allow-env`: both `args()` and `var()` return Err (Default Deny)
    let denied_caps = RunCapabilities {
        allow_fs: vec![sandbox_dir.clone()],
        program_args: vec!["cli_arg0".to_string()],
        ..RunCapabilities::default()
    };
    let r_denied = run_wasm_with_caps(&wasi_wasm, &denied_caps).unwrap();
    assert!(
        r_denied.status.success(),
        "wasi_m31 denied run failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_denied.stdout),
        String::from_utf8_lossy(&r_denied.stderr)
    );
    let s_denied = String::from_utf8_lossy(&r_denied.stdout);
    assert!(
        s_denied.contains("VELO\nTRAVERSAL:DENIED\nARGS:DENIED\nENV:DENIED\n"),
        "expected Default-Deny args/env & traversal denial, got:\n{s_denied}"
    );
    assert!(
        String::from_utf8_lossy(&r_denied.stderr).contains("wasi_stderr_ok\n"),
        "expected stderr line parity"
    );

    // With env granted: `args()` returns `cli_arg0` and `var()` returns Ok("ok_m31")
    let allow_caps = RunCapabilities {
        allow_fs: vec![sandbox_dir.clone()],
        env_vars: vec![("VELO_M31_SECRET".to_string(), "ok_m31".to_string())],
        program_args: vec!["cli_arg0".to_string()],
        ..RunCapabilities::default()
    };
    let r_allow = run_wasm_with_caps(&wasi_wasm, &allow_caps).unwrap();
    assert!(r_allow.status.success());
    let s_allow = String::from_utf8_lossy(&r_allow.stdout);
    assert!(
        s_allow.contains("ARGS:cli_arg0\nENV:ok_m31\n"),
        "expected allowed args & env read, got:\n{s_allow}"
    );

    // Parity check vs Stage 0 `velo run --allow-fs <sandbox> --allow-env --env VELO_M31_SECRET=ok_m31`
    let s0_wasi = Command::new(velo_bin())
        .args([
            "run",
            "--allow-fs",
            sandbox_dir.to_str().unwrap(),
            "--allow-env",
            "--env",
            "VELO_M31_SECRET=ok_m31",
            wasi_path.to_str().unwrap(),
            "--",
            "cli_arg0",
        ])
        .output()
        .unwrap();
    assert!(s0_wasi.status.success());
    assert_eq!(
        s_allow.as_ref(),
        String::from_utf8_lossy(&s0_wasi.stdout).as_ref(),
        "Stage 2 WASI stdout must match Stage 0 `velo run`"
    );
    assert_eq!(
        String::from_utf8_lossy(&r_allow.stderr).as_ref(),
        String::from_utf8_lossy(&s0_wasi.stderr).as_ref(),
        "Stage 2 WASI stderr must match Stage 0 `velo run`"
    );

    // 3. Checked overflow trap & explicit E0701 Stage 3 boundary (`unsafe`, `trait`, closure)
    let trap_path = base.join("trap_m31.velo");
    let trap_wasm = base.join("trap_m31.wasm");
    fs::write(
        &trap_path,
        "fn main() -> Unit {\n    let x: Int8 = 127i8\n    let y = x + 1i8\n    assert(y > 0i8)\n}\n",
    )
    .unwrap();
    let (tc, tj) = run_veloc_both(
        &wasm_bin,
        &native_bin,
        std::slice::from_ref(&base),
        &[
            "build",
            trap_path.to_str().unwrap(),
            "-o",
            trap_wasm.to_str().unwrap(),
        ],
    );
    assert_eq!(tc, 0, "trap fixture build failed: {tj}");
    let trap_exec = run_wasm_with_caps(&trap_wasm, &RunCapabilities::default()).unwrap();
    assert!(
        !trap_exec.status.success(),
        "Int8 checked overflow must trap at runtime"
    );

    for (name, bad_src) in [
        ("trait_e0701", "trait T { fn f(&self) -> Int64 }\nfn main() -> Unit {}\n"),
        (
            "unsafe_e0701",
            "fn main() -> Unit effects [sys.unsafe] {\n    unsafe { let _ = 1 }\n}\n",
        ),
        (
            "closure_e0701",
            "fn main() -> Unit {\n    let f = |x: Int64| -> Int64 { return x }\n}\n",
        ),
    ] {
        let bp = base.join(format!("{name}.velo"));
        let bw = base.join(format!("{name}.wasm"));
        fs::write(&bp, bad_src).unwrap();
        let (bc, bj) = run_veloc_both(
            &wasm_bin,
            &native_bin,
            std::slice::from_ref(&base),
            &["build", bp.to_str().unwrap(), "-o", bw.to_str().unwrap()],
        );
        assert_eq!(bc, 1, "{name}: expected Stage 3 boundary exit 1");
        assert!(bj.contains("E0701"), "{name}: expected E0701, got {bj}");
        assert!(!bw.exists(), "{name}: aborted build must not emit wasm");
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_38c_real_fixed_point_self_hosting_veloc2_equals_veloc3() {
    let root = repo_root();
    let (base, veloc1_wasm, veloc1_native) = build_veloc_pair("at38c");
    let main_entry = root.join("veloc/src/main.velo");
    let veloc2_wasm = base.join("veloc2.wasm");
    let veloc2_from_wasm = base.join("veloc2_from_wasm.wasm");
    let veloc3_wasm = base.join("veloc3.wasm");

    // 1. Native Stage 2 compiler builds veloc2.wasm from veloc/src/main.velo
    let cli_caps = |dirs: Vec<PathBuf>, args: Vec<String>| RunCapabilities {
        allow_fs: dirs,
        env_vars: vec![("VELOC_RUN".to_string(), "1".to_string())],
        program_args: args,
        ..RunCapabilities::default()
    };

    let build2_native = run_native_with_caps(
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
    .expect("veloc1_native builds veloc2.wasm");
    let b2n_stdout = String::from_utf8_lossy(&build2_native.stdout);
    assert!(
        build2_native.status.success(),
        "veloc1_native failed to self-compile veloc2.wasm:\nstdout={b2n_stdout}\nstderr={}",
        String::from_utf8_lossy(&build2_native.stderr)
    );
    assert!(
        b2n_stdout.contains("\"ir_verified\":true") && b2n_stdout.contains("\"ok\":true"),
        "expected build JSON from veloc1_native, got:\n{b2n_stdout}"
    );

    // 2. WASM Stage 2 compiler produces bit-identical veloc2_from_wasm.wasm
    let build2_wasm = run_wasm_with_caps(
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
    .expect("veloc1.wasm builds veloc2_from_wasm.wasm");
    assert!(
        build2_wasm.status.success(),
        "veloc1.wasm failed to self-compile:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&build2_wasm.stdout),
        String::from_utf8_lossy(&build2_wasm.stderr)
    );
    let bytes2 = fs::read(&veloc2_wasm).unwrap();
    let bytes2_w = fs::read(&veloc2_from_wasm).unwrap();
    let _ = inspect_wasm_imports_and_no_floats(&bytes2, "veloc2.wasm");
    assert_eq!(
        bytes2, bytes2_w,
        "veloc1_native and veloc1.wasm produced different veloc2.wasm binaries!"
    );

    // 3. `veloc2.wasm` executes itself under Wasmtime to pass self-check and compile `veloc3.wasm`
    let sc2 = run_wasm_with_caps(
        &veloc2_wasm,
        &cli_caps(vec![], vec!["self-check".to_string()]),
    )
    .expect("veloc2.wasm self-check");
    assert!(sc2.status.success());
    assert!(String::from_utf8_lossy(&sc2.stdout).contains("\"ok\":true"));

    let build3 = run_wasm_with_caps(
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
    .expect("veloc2.wasm builds veloc3.wasm");
    let b3_stdout = String::from_utf8_lossy(&build3.stdout);
    assert!(
        build3.status.success() && b3_stdout.contains("\"cmd\":\"build\"") && b3_stdout.contains("\"ok\":true"),
        "veloc2.wasm failed to compile veloc3.wasm:\nstdout={b3_stdout}\nstderr={}",
        String::from_utf8_lossy(&build3.stderr)
    );

    // 4. Bit-for-bit fixed-point equality: veloc2.wasm == veloc3.wasm
    let bytes3 = fs::read(&veloc3_wasm).unwrap();
    assert_eq!(
        bytes2, bytes3,
        "fixed-point self-hosting failed: veloc2.wasm != veloc3.wasm"
    );

    // 5. Gen-3 (`veloc3.wasm`) compiles and runs a real composite program cleanly
    let smoke_src = base.join("gen3_smoke.velo");
    let smoke_wasm = base.join("gen3_smoke.wasm");
    fs::write(
        &smoke_src,
        "struct Pair { pub a: Decimal, pub b: Decimal }\nfn main() -> Unit effects [io.stdout] {\n    let p = Pair { a: 0.1, b: 0.2 }\n    assert(p.a + p.b == 0.3)\n    let mut m = HashMap::<String, Int64>::new()\n    m.insert(\"gen\", 3)\n    print(m.get(\"gen\").unwrap())\n}\n",
    )
    .unwrap();
    let gen3_build = run_wasm_with_caps(
        &veloc3_wasm,
        &cli_caps(
            vec![base.clone()],
            vec![
                "build".to_string(),
                smoke_src.to_str().unwrap().to_string(),
                "-o".to_string(),
                smoke_wasm.to_str().unwrap().to_string(),
            ],
        ),
    )
    .unwrap();
    assert!(gen3_build.status.success());
    let smoke_run = run_wasm_with_caps(&smoke_wasm, &RunCapabilities::default()).unwrap();
    assert!(smoke_run.status.success());
    assert_eq!(String::from_utf8_lossy(&smoke_run.stdout).trim(), "3");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn at_38d_m31_bilingual_docs_spec_verified_and_zero_username_hygiene() {
    let root = repo_root();

    let spec = fs::read_to_string(
        root.join(
            "SPECIFICATIONS/COMPILER/VELO-SPEC-034-veloc-stage2-composites-wasi-and-self-hosting.md",
        ),
    )
    .expect("read VELO-SPEC-034");
    assert!(
        spec.contains("**Estado:** `VERIFIED`"),
        "VELO-SPEC-034 must be VERIFIED"
    );

    let registry = fs::read_to_string(root.join("SPECIFICATIONS/REGISTRY.md")).unwrap();
    assert!(
        registry.contains("VELO-SPEC-034") && registry.contains("VERIFIED"),
        "REGISTRY.md must list VELO-SPEC-034 as VERIFIED"
    );

    for (rel, needle) in [
        ("README.md", "VELO-SPEC-034"),
        ("README.es.md", "VELO-SPEC-034"),
        ("docs/GETTING_STARTED.md", "veloc2.wasm"),
        ("docs/GETTING_STARTED.es.md", "veloc2.wasm"),
        ("docs/LANGUAGE_TOUR.md", "fixed-point"),
        ("docs/LANGUAGE_TOUR.es.md", "punto fijo"),
        ("CHANGELOG.md", "VELO-SPEC-034"),
        ("CHANGELOG.es.md", "VELO-SPEC-034"),
    ] {
        let content = fs::read_to_string(root.join(rel)).unwrap();
        assert!(
            content.contains(needle),
            "{rel} must contain M31 anchor `{needle}`"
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
        "SPECIFICATIONS/COMPILER/VELO-SPEC-034-veloc-stage2-composites-wasi-and-self-hosting.md",
        "veloc/src/ast.velo",
        "veloc/src/parser.velo",
        "veloc/src/ir.velo",
        "veloc/src/wasm_bin.velo",
        "veloc/src/codegen_rt_col.velo",
        "veloc/src/codegen_rt_wasi.velo",
        "veloc/src/codegen_wasm.velo",
        "veloc/src/main.velo",
    ] {
        let lower = fs::read_to_string(root.join(rel))
            .unwrap()
            .to_ascii_lowercase();
        assert!(
            !lower.contains(&forbidden_a) && !lower.contains(&forbidden_b),
            "forbidden personal username detected in {rel}"
        );
    }
}
