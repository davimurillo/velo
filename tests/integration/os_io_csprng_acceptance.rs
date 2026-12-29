//! Acceptance Tests for M19 (`VELO-SPEC-022`):
//! - `AT-26a`: Bit-for-bit WASM vs LLVM Native parity (`O0`/`O1`) with `--allow-fs`, `--env`,
//!   program args (`--`), and piped `stdin`: `write_string`/`read_to_string`/`write_bytes`/
//!   `read_bytes`/`exists`, `NotFound (13)`, `InvalidUtf8 (17)`, `eprint` on `stderr`,
//!   `read_line` from `stdin` (UTF-8 + `\r\n`), `env::args()`, `env::var()`, and `process::exit(42)`.
//! - `AT-26b`: Strict Default-Deny runtime enforcement in BOTH WASM and LLVM Native (including
//!   via `velo run` CLI): denied FS/Env/CSPRNG return `PermissionDenied (14)`, path traversal
//!   (`../` and out-of-sandbox absolute paths) return `PermissionDenied (14)`, and internal
//!   `__VELO_*` sandbox variables never leak to `env::var`.
//! - `AT-26c`: Real OS/WASI CSPRNG (`std::crypto::random_bytes`) with `--allow-random` in BOTH
//!   WASM and LLVM Native (lengths 0 & 32, negative length -> `InvalidFormat (5)`, two consecutive
//!   32-byte draws distinct + SHA-256 integration) + `velo fmt --check` on all 5 new `std::*`
//!   modules and `examples/os_io_and_csprng.velo`.
//! - `AT-26d`: Static negative diagnostics `E0501` (direct & transitive) when omitting `fs.read`,
//!   `fs.write`, `io.stderr`, `io.stdin`, `env.read`, `process.exit`, or `crypto.random`, parent
//!   effect subsumption (`fs`, `io`, `env`, `process`, `crypto`), and `W0101` on discarded `Result`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::{
    assert_wasm_and_native_parity_with_caps, compile_and_run_native_with_caps,
    compile_and_run_with_caps,
};
use velo_driver::{CompileOptions, RunCapabilities, check_source};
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

fn make_sandbox_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("velo_m19_{}_{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create sandbox dir");
    dir
}

#[test]
fn at_26a_os_wasi_fs_io_env_args_and_process_exit_parity() {
    let sandbox = make_sandbox_dir("at26a");
    let sandbox_str = sandbox.to_string_lossy().to_string();

    let src = format!(
        r#"
import std::fs {{ write_string, read_to_string, write_bytes, read_bytes, exists }}
import std::io {{ eprint, read_line }}
import std::env {{ args, var }}

fn main() -> Result<Unit, Error> effects [io.stdout, io.stderr, io.stdin, fs.read, fs.write, env.read] {{
    let dir = "{sandbox_str}"
    let txt_path = dir + "/ledger.txt"
    let bin_path = dir + "/raw.bin"
    let missing_path = dir + "/does_not_exist.txt"

    // 1. exists false -> write_string -> exists true -> read_to_string
    assert(!exists(missing_path + "")?)
    write_string(txt_path + "", "Perú € 0.1+0.2=0.3")?
    assert(exists(txt_path + "")?)
    let loaded = read_to_string(txt_path)?
    assert(loaded == "Perú € 0.1+0.2=0.3")

    // 2. read missing file -> NotFound (13)
    let miss_code = match read_to_string(missing_path) {{
        Ok(_) => -1,
        Err(e) => e.code(),
    }}
    assert(miss_code == 13)

    // 3. write_bytes / read_bytes + invalid UTF-8 -> InvalidUtf8 (17)
    let bad_utf8: Bytes = [0xFFu8, 0xFEu8, 0x41u8]
    write_bytes(bin_path + "", bad_utf8.as_slice())?
    let read_raw = read_bytes(bin_path + "")?
    assert(read_raw.len() == 3)
    assert(read_raw[0] == 0xFFu8)
    assert(read_raw[2] == 0x41u8)
    let utf8_err = match read_to_string(bin_path) {{
        Ok(_) => -1,
        Err(e) => e.code(),
    }}
    assert(utf8_err == 17)

    // 4. stderr (`eprint`) and stdin (`read_line` with CRLF & multibyte UTF-8)
    eprint("stderr:ok")
    let line = read_line()?
    assert(line == "Hola Perú €")

    // 5. CLI args (`argv[1..]`) and environment variables
    let cli = args()?
    assert(cli.len() == 2)
    assert(cli[0] == "arg_one")
    assert(cli[1] == "arg_two")

    let v = var("VELO_TEST_KEY")?
    assert(v == "exact_18")
    let unset_code = match var("VELO_UNSET_VAR_999") {{
        Ok(_) => -1,
        Err(e) => e.code(),
    }}
    assert(unset_code == 13)

    print(loaded)
    print(line)
    print(v)
    print(cli[0] + ":" + cli[1])
    return Ok(())
}}
"#
    );

    let caps = RunCapabilities {
        allow_fs: vec![sandbox.clone()],
        env_vars: vec![("VELO_TEST_KEY".to_string(), "exact_18".to_string())],
        program_args: vec!["arg_one".to_string(), "arg_two".to_string()],
        stdin_bytes: Some("Hola Perú €\r\nsecond_line\n".as_bytes().to_vec()),
        ..RunCapabilities::default()
    };

    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity_with_caps(
            "at_26a.velo",
            &src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
            &caps,
        );
        assert!(out.status.success(), "at_26a failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "Perú € 0.1+0.2=0.3\nHola Perú €\nexact_18\narg_one:arg_two"
        );
        assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "stderr:ok");
    }

    // 6. `std::process::exit(42)` returns exact exit status 42 in BOTH WASM and LLVM Native
    let exit_src = r#"
import std::process { exit }

fn main() -> Unit effects [io.stdout, process.exit] {
    print("before_exit")
    exit(42i32)
    print("unreachable")
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity_with_caps(
            "at_26a_exit.velo",
            exit_src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
            &RunCapabilities::default(),
        );
        assert_eq!(out.status.code(), Some(42));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "before_exit");
    }

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn at_26b_strict_default_deny_sandbox_and_path_traversal_protection() {
    let parent = make_sandbox_dir("at26b_root");
    let allowed = parent.join("allowed");
    fs::create_dir_all(&allowed).expect("create allowed subdir");
    let secret = parent.join("secret.txt");
    fs::write(&secret, "top_secret").expect("write secret outside sandbox");

    let allowed_str = allowed.to_string_lossy().to_string();
    let secret_str = secret.to_string_lossy().to_string();

    // Part 1: ZERO capabilities granted -> FS, Env, Args, and CSPRNG ALL return PermissionDenied (14)
    let deny_all_src = format!(
        r#"
import std::fs {{ read_to_string, write_string, exists }}
import std::env {{ args, var }}
import std::crypto {{ random_bytes }}

fn err_code_str(r: Result<String, Error>) -> Int64 {{
    return match r {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
}}

fn main() -> Result<Unit, Error> effects [io.stdout, fs, env, crypto] {{
    assert(err_code_str(read_to_string("{allowed_str}/x.txt")) == 14)
    let w_code = match write_string("{allowed_str}/x.txt", "nope") {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(w_code == 14)
    let ex_code = match exists("{allowed_str}/x.txt") {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(ex_code == 14)
    let a_code = match args() {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(a_code == 14)
    assert(err_code_str(var("PATH")) == 14)
    let rnd_code = match random_bytes(16) {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(rnd_code == 14)
    print("all_denied_14")
    return Ok(())
}}
"#
    );

    let out1 = assert_wasm_and_native_parity_with_caps(
        "at_26b_deny_all.velo",
        &deny_all_src,
        CompileOptions::default(),
        &RunCapabilities::default(),
    );
    assert!(out1.status.success());
    assert_eq!(String::from_utf8_lossy(&out1.stdout).trim(), "all_denied_14");

    // Part 2: `--allow-fs <allowed>` + `--env OK=1`:
    //   - `../secret.txt` traversal & direct `<secret>` path MUST return PermissionDenied (14)
    //   - internal `__VELO_SANDBOX` & `__VELO_ALLOW_ENV` MUST NOT leak (return NotFound = 13)
    let escape_src = format!(
        r#"
import std::fs {{ read_to_string, write_string }}
import std::env {{ var }}

fn main() -> Result<Unit, Error> effects [io.stdout, fs, env] {{
    let trav_code = match read_to_string("{allowed_str}/../secret.txt") {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(trav_code == 14)

    let abs_code = match read_to_string("{secret_str}") {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(abs_code == 14)

    let write_escape = match write_string("{allowed_str}/../pwn.txt", "bad") {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(write_escape == 14)

    let leak1 = match var("__VELO_SANDBOX") {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(leak1 == 13)
    let leak2 = match var("__VELO_ALLOW_ENV") {{
        Ok(_) => 0,
        Err(e) => e.code(),
    }}
    assert(leak2 == 13)
    assert(var("OK")? == "1")
    print("sandbox_intact")
    return Ok(())
}}
"#
    );

    let scoped_caps = RunCapabilities {
        allow_fs: vec![allowed.clone()],
        env_vars: vec![("OK".to_string(), "1".to_string())],
        ..RunCapabilities::default()
    };
    let out2 = assert_wasm_and_native_parity_with_caps(
        "at_26b_escape.velo",
        &escape_src,
        CompileOptions::default(),
        &scoped_caps,
    );
    assert!(out2.status.success());
    assert_eq!(String::from_utf8_lossy(&out2.stdout).trim(), "sandbox_intact");
    assert!(
        !parent.join("pwn.txt").exists(),
        "path traversal must never create files outside sandbox"
    );

    // Part 3: Real `velo run` CLI test for BOTH targets with explicit flags
    let demo_path = allowed.join("cli_demo.txt");
    let demo_str = demo_path.to_string_lossy().to_string();
    let example_path = repo_root().join("examples/os_io_and_csprng.velo");
    for target in ["wasm32-wasi", "native"] {
        let out = Command::new(velo_bin())
            .args([
                "run",
                "--target",
                target,
                "--allow-fs",
                &allowed_str,
                "--env",
                "VELO_APP=vault",
                "--allow-random",
                example_path.to_str().unwrap(),
                "--",
                &demo_str,
            ])
            .output()
            .expect("run velo CLI");
        assert!(
            out.status.success(),
            "`velo run --target {target}` failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "vault\nVELO exact 0.1+0.2=0.3\ncsprng:ok"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stderr).trim(),
            "velo m19: os io & csprng check"
        );
    }

    let _ = fs::remove_dir_all(&parent);
}

#[test]
fn at_26c_os_wasi_csprng_entropy_and_fmt_check() {
    let src = r#"
import std::crypto { random_bytes }
import std::hash { sha256_bytes, bytes_to_hex }

fn main() -> Result<Unit, Error> effects [io.stdout, crypto.random] {
    let empty = random_bytes(0)?
    assert(empty.len() == 0)

    let neg_code = match random_bytes(-1) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(neg_code == 5)

    let a = random_bytes(32)?
    let b = random_bytes(32)?
    assert(a.len() == 32)
    assert(b.len() == 32)

    // Verify the two 256-bit random draws differ and are non-zero
    let mut diffs = 0
    let mut non_zero = 0
    let mut i = 0
    while i < 32 {
        if a[i] != b[i] {
            diffs = diffs + 1
        }
        if a[i] != 0u8 {
            non_zero = non_zero + 1
        }
        i = i + 1
    }
    assert(diffs > 0)
    assert(non_zero > 0)

    // SHA-256 over OS CSPRNG entropy produces distinct 64-char hex digests
    let ha = bytes_to_hex(sha256_bytes(a.as_slice()).as_slice())
    let hb = bytes_to_hex(sha256_bytes(b.as_slice()).as_slice())
    assert(ha.len() == 64)
    assert(hb.len() == 64)
    assert(ha != hb)

    print("csprng_verified")
    return Ok(())
}
"#;

    let caps = RunCapabilities {
        allow_random: true,
        ..RunCapabilities::default()
    };

    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let opts = CompileOptions {
            opt_level,
            ..CompileOptions::default()
        };
        let wasm_out = compile_and_run_with_caps("at_26c.velo", src, opts, &caps);
        assert!(
            wasm_out.status.success(),
            "WASM CSPRNG failed at {opt_level:?}: {}",
            String::from_utf8_lossy(&wasm_out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&wasm_out.stdout).trim(), "csprng_verified");

        let native_out = compile_and_run_native_with_caps("at_26c.velo", src, opts, &caps);
        assert!(
            native_out.status.success(),
            "Native CSPRNG failed at {opt_level:?}: {}",
            String::from_utf8_lossy(&native_out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&native_out.stdout).trim(),
            "csprng_verified"
        );
    }

    // Verify canonical formatting on all 5 new std modules and the M19 reference example
    for rel in [
        "standard_library/core/fs.velo",
        "standard_library/core/io.velo",
        "standard_library/core/env.velo",
        "standard_library/core/process.velo",
        "standard_library/core/crypto.velo",
        "examples/os_io_and_csprng.velo",
    ] {
        let fmt_out = Command::new(velo_bin())
            .args(["fmt", "--check", repo_root().join(rel).to_str().unwrap()])
            .output()
            .expect("run velo fmt --check");
        assert!(
            fmt_out.status.success(),
            "`velo fmt --check {rel}` failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&fmt_out.stdout),
            String::from_utf8_lossy(&fmt_out.stderr)
        );
    }
}

#[test]
fn at_26d_default_deny_effect_checks_parent_subsumption_and_unused_result() {
    // 1. Missing each of the 7 new effects emits E0501 (direct & transitive)
    let missing_effects_src = r#"
import std::fs { read_to_string, write_string }
import std::io { eprint, read_line }
import std::env { var }
import std::process { exit }
import std::crypto { random_bytes }

fn helper_read() -> Result<String, Error> effects [fs.read] {
    return read_to_string("a.txt")
}

fn bad_caller() -> Unit {
    let _r1 = helper_read()
    let _r2 = write_string("b.txt", "x")
    eprint("err")
    let _r3 = read_line()
    let _r4 = var("HOME")
    let _r5 = random_bytes(16)
    exit(0i32)
}

fn main() -> Unit {}
"#;
    let r1 = check_source("missing_eff.velo", missing_effects_src, CompileOptions::default());
    let e0501_count = r1
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0501")
        .count();
    assert!(
        e0501_count >= 7,
        "expected >=7 E0501 diagnostics for missing M19 effects, got {e0501_count}: {:?}",
        r1.diagnostics.items()
    );

    // 2. Parent effects (`fs`, `io`, `env`, `process`, `crypto`) subsume all child effects,
    //    and ignoring returned Results triggers W0101.
    let parent_and_w0101_src = r#"
import std::fs { read_to_string, write_string }
import std::io { eprint, read_line }
import std::env { args, var }
import std::process { exit }
import std::crypto { random_bytes }

fn main() -> Unit effects [fs, io, env, process, crypto] {
    read_to_string("a.txt")
    write_string("b.txt", "ok")
    read_line()
    args()
    var("HOME")
    random_bytes(8)
    eprint("ok")
    exit(0i32)
}
"#;
    let r2 = check_source(
        "parent_subsumption.velo",
        parent_and_w0101_src,
        CompileOptions::default(),
    );
    assert!(
        !r2.diagnostics.has_errors(),
        "parent effects must subsume child M19 effects without errors: {:?}",
        r2.diagnostics.items()
    );
    let w0101_count = r2
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "W0101")
        .count();
    assert!(
        w0101_count >= 6,
        "expected >=6 W0101 warnings on discarded M19 Results, got {w0101_count}: {:?}",
        r2.diagnostics.items()
    );
}
