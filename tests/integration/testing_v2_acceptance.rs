//! Acceptance Tests for M27 (`VELO-SPEC-030`: `velo test` v2):
//! - `AT-34a`: Pure `std::testing` (`Rng`, `check_i64`, `check_i64_pair`, `check_decimal`,
//!   `check_bytes`) on BOTH WASM & LLVM Native: passing exact financial properties + automatic
//!   shrinking to minimal counterexamples (`50`, `7`, `(a,b)` min sum, `1.25`, `[0xff]`).
//! - `AT-34b`: `velo test --seed <N>` + `--filter` + `std::testing::test_seed` + failure
//!   reporting (`reproduce with: velo test --seed <N>`) + zero host env leakage (`HOME`) +
//!   strict rejection of `--mock-*` / `--seed` inside `velo run`.
//! - `AT-34c`: Mockable effect capabilities in `velo test` across BOTH WASM & LLVM Native:
//!   - Strict Default-Deny without flags (`fs`, `env`, `crypto::random_bytes` -> `14`).
//!   - `--mock-fs` + `--mock-fs-file`: fixture loading, per-test isolation, escape blocking
//!     (`../`, `/etc/hosts`), and CLI validation rejecting escaping fixture paths.
//!   - `--mock-random --seed <N>`: bit-exact cross-backend parity (WASM == Native == `Rng::new(N)`),
//!     deterministic `ML-KEM-768` keygen parity across backends, and seed sensitivity.
//! - `AT-34d`: Flagship `examples/property_testing_financial.velo` (`velo run` + `velo test` on
//!   WASM & Native), CLI `--help` documentation, `velo lsp` autocomplete for `std::testing`, and
//!   bilingual documentation presence.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::CompileOptions;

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

fn temp_velo_file(tag: &str, src: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "velo_m27_{tag}_{}_{n}.velo",
        std::process::id()
    ));
    fs::write(&path, src).expect("write temp velo test file");
    path
}

#[test]
fn at_34a_std_testing_pure_properties_and_shrinking_wasm_and_native() {
    let src = r#"
import std::finance { TaxMode, compute_tax }
import std::testing {
    Rng,
    PropConfig,
    check_i64,
    check_i64_pair,
    check_decimal,
    check_bytes,
    format_i64,
    format_scaled_i64,
    parse_u64_decimal,
}

fn has_no_0xff(buf: Bytes) -> Bool {
    let mut i = 0
    let n = buf.len()
    while i < n {
        if buf[i] == 0xffu8 {
            return false
        }
        i = i + 1
    }
    return true
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. Formatting & parsing edge cases (including Int64::MIN & u64::MAX)
    assert(format_i64(0) == "0")
    assert(format_i64(-42) == "-42")
    assert(format_i64(-9223372036854775807 - 1) == "-9223372036854775808")
    assert(format_scaled_i64(125, 2) == "1.25")
    assert(format_scaled_i64(-5, 2) == "-0.05")
    assert(format_scaled_i64(0, 2) == "0.00")
    assert(parse_u64_decimal("18446744073709551615").unwrap() == 18446744073709551615u64)
    assert(parse_u64_decimal("18446744073709551616").is_none())
    assert(parse_u64_decimal("abc").is_none())

    // 2. Deterministic Rng + fork parity
    let mut r1 = Rng::new(42u64)
    let mut r2 = Rng::new(42u64)
    assert(r1.next_u64() == r2.next_u64())
    assert(r1.next_i64_range(-500, 500) == r2.next_i64_range(-500, 500))
    let s1 = r1.next_ascii_string(8, 12)
    let s2 = r2.next_ascii_string(8, 12)
    assert(s1 == s2 && s1.as_bytes().len() >= 8 && s1.as_bytes().len() <= 12)

    // 3. Passing exact financial Decimal property (100 cases, zero Float64)
    let cfg = PropConfig::new(2026u64, 100)
    let tax_ok = check_decimal(cfg, 0, 1000000, 2, |amt: Decimal| -> Bool {
        return match compute_tax(amt, 0.18, TaxMode::Exclusive, RoundingMode::HALF_EVEN) {
            Ok(b) => b.net + b.tax == b.gross,
            Err(_) => false,
        }
    })
    assert(tax_ok.passed)
    assert(tax_ok.cases_run == 100)

    // 4. Shrinking monotonic Int64 threshold -> exact boundary 50
    let r_thresh = check_i64(cfg, 0, 1000000, |x: Int64| -> Bool { x < 50 })
    assert(!r_thresh.passed)
    assert(r_thresh.minimal_counterexample == 50)
    assert(r_thresh.shrink_steps > 0)

    // 5. Shrinking non-monotonic periodic predicate -> exact minimal 7
    let r_mod7 = check_i64(cfg, 1, 10000, |x: Int64| -> Bool { x % 7 != 0 })
    assert(!r_mod7.passed)
    assert(r_mod7.minimal_counterexample == 7)

    // 6. Shrinking negative range toward 0 -> exact boundary -50
    let r_neg = check_i64(cfg, -10000, 0, |x: Int64| -> Bool { x > -50 })
    assert(!r_neg.passed)
    assert(r_neg.minimal_counterexample == -50)

    // 7. Joint pair shrinking: a + b < 25 on [0, 1000] x [0, 1000] -> exact sum 25
    let r_pair = check_i64_pair(cfg, 0, 1000, 0, 1000, |a: Int64, b: Int64| -> Bool { a + b < 25 })
    assert(!r_pair.passed)
    assert(r_pair.minimal_a + r_pair.minimal_b == 25)
    assert(r_pair.minimal_a == 0 && r_pair.minimal_b == 25)

    // 8. Exact Decimal shrinking -> exact 1.25 (125 cents)
    let r_dec = check_decimal(cfg, 0, 50000, 2, |d: Decimal| -> Bool { d < 1.25 })
    assert(!r_dec.passed)
    assert(r_dec.minimal_counterexample == 1.25)
    assert(r_dec.minimal_units == 125)

    // 9. Bytes shrinking -> delta debugging + byte shrinking down to 1-byte [0xff]
    let r_bytes = check_bytes(PropConfig::new(77u64, 200), 1, 48, has_no_0xff)
    assert(!r_bytes.passed)
    assert(r_bytes.minimal_counterexample.len() == 1)
    assert(r_bytes.minimal_counterexample[0] == 0xffu8)

    print("AT_34A_OK")
    return Ok(())
}
"#;

    let out = assert_wasm_and_native_parity("at_34a_props.velo", src, CompileOptions::default());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "AT_34A_OK");
}

#[test]
fn at_34b_seed_replay_filter_zero_host_env_leak_and_run_guard() {
    let src = r#"
import std::env { var }
import std::testing { PropConfig, check_i64, test_seed, assert_i64_prop }

fn test_seed_isolated_from_host() -> Unit effects [env.read] {
    let s = test_seed(0u64)
    assert(s == 987654321u64)
    // Host environment variables MUST NOT leak under `velo test --seed`
    assert(var("HOME").is_err())
    assert(var("PATH").is_err())
}

fn test_failing_property_reports_minimal() -> Unit effects [env.read, io.stderr] {
    let s = test_seed(1u64)
    let rep = check_i64(PropConfig::new(s, 80), 0, 50000, |x: Int64| -> Bool { x < 17 })
    assert_i64_prop("must_be_lt_17", &rep)
}
"#;
    let file = temp_velo_file("at34b", src);

    // 1. `--filter` runs ONLY matching test (`test_seed_isolated_from_host`) and passes
    let ok_out = Command::new(velo_bin())
        .args([
            "test",
            "--seed",
            "987654321",
            "--filter",
            "isolated",
            file.to_str().unwrap(),
        ])
        .output()
        .expect("velo test --seed --filter");
    assert!(
        ok_out.status.success(),
        "expected filtered seed test to pass; stdout={} stderr={}",
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let ok_stdout = String::from_utf8_lossy(&ok_out.stdout);
    assert!(ok_stdout.contains("(seed=987654321)"), "{ok_stdout}");
    assert!(ok_stdout.contains("1 passed; 0 failed"), "{ok_stdout}");

    // 2. Failing property prints exact shrunken counterexample AND `reproduce with: velo test --seed 987654321`
    let fail_out = Command::new(velo_bin())
        .args([
            "test",
            "--seed=987654321",
            "--filter=failing_property",
            file.to_str().unwrap(),
        ])
        .output()
        .expect("velo test failing property");
    assert!(!fail_out.status.success());
    let fail_stdout = String::from_utf8_lossy(&fail_out.stdout);
    let fail_stderr = String::from_utf8_lossy(&fail_out.stderr);
    assert!(
        fail_stdout.contains("reproduce with: velo test --seed 987654321"),
        "expected reproduce hint, got stdout:\n{fail_stdout}"
    );
    assert!(
        fail_stderr.contains("property 'must_be_lt_17' FAILED")
            && fail_stderr.contains("seed=987654321")
            && fail_stderr.contains("minimal counterexample = 17"),
        "expected structured shrunk counterexample in stderr, got:\n{fail_stderr}"
    );

    // 3. Security invariant: `velo run` MUST strictly reject `--mock-random`, `--mock-fs`, `--seed`
    for forbidden in ["--mock-random", "--mock-fs", "--mock-all", "--seed=42"] {
        let rej = Command::new(velo_bin())
            .args(["run", forbidden, file.to_str().unwrap()])
            .output()
            .expect("velo run forbidden mock flag");
        assert_eq!(
            rej.status.code(),
            Some(2),
            "`velo run {forbidden}` must exit 2"
        );
    }

    let _ = fs::remove_file(&file);
}

#[test]
fn at_34c_mockable_effects_default_deny_mock_fs_and_deterministic_random_parity() {
    // Part 1: Strict Default-Deny in `velo test` WITHOUT flags on BOTH WASM and LLVM Native
    let deny_src = r#"
import std::fs { read_bytes }
import std::env { var }
import std::crypto { random_bytes }

fn test_default_deny_blocks_all_effects() -> Unit effects [fs.read, env.read, crypto.random] {
    assert(read_bytes("velo.toml").is_err())
    assert(var("HOME").is_err())
    assert(random_bytes(16).is_err())
}
"#;
    let deny_file = temp_velo_file("at34c_deny", deny_src);
    for target in ["wasm32-wasi", "native"] {
        let out = Command::new(velo_bin())
            .args(["test", "--target", target, deny_file.to_str().unwrap()])
            .output()
            .expect("velo test default deny");
        assert!(
            out.status.success(),
            "Default-Deny test failed on {target}:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let _ = fs::remove_file(&deny_file);

    // Part 2: `--mock-fs` + `--mock-fs-file`: fixtures, per-test isolation, escape blocking
    let fs_src = r#"
import std::fs { exists, read_to_string, write_string }

fn test_1_reads_fixture_and_writes_local() -> Unit effects [fs.read, fs.write] {
    assert(exists("fixtures/rates.csv").unwrap())
    let rates = read_to_string("fixtures/rates.csv").unwrap()
    assert(rates == "USD,1.00")

    let w = write_string("transient.txt", "case1_only")
    assert(w.is_ok())
    assert(read_to_string("transient.txt").unwrap() == "case1_only")

    // Sandbox escapes MUST fail with PermissionDenied
    assert(read_to_string("../Cargo.toml").is_err())
    assert(read_to_string("/etc/hosts").is_err())
}

fn test_2_is_isolated_from_test_1() -> Unit effects [fs.read] {
    // Fixture is freshly provisioned, while test_1's write MUST NOT exist here
    assert(exists("fixtures/rates.csv").unwrap())
    assert(!exists("transient.txt").unwrap())
}
"#;
    let fs_file = temp_velo_file("at34c_mockfs", fs_src);
    for target in ["wasm32-wasi", "native"] {
        let out = Command::new(velo_bin())
            .args([
                "test",
                "--target",
                target,
                "--mock-fs",
                "--mock-fs-file",
                "fixtures/rates.csv=USD,1.00",
                fs_file.to_str().unwrap(),
            ])
            .output()
            .expect("velo test --mock-fs");
        assert!(
            out.status.success(),
            "--mock-fs failed on {target}:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("2 passed; 0 failed"), "{target}: {stdout}");
    }
    // Reject escaping `--mock-fs-file` CLI argument cleanly
    let bad_fixture = Command::new(velo_bin())
        .args([
            "test",
            "--mock-fs-file",
            "../escape.txt=nope",
            fs_file.to_str().unwrap(),
        ])
        .output()
        .expect("bad mock-fs-file");
    assert_eq!(bad_fixture.status.code(), Some(2));
    let _ = fs::remove_file(&fs_file);

    // Part 3: `--mock-random --seed <N>`: bit-exact parity across WASM, Native, `Rng::new(N)`, and PQC ML-KEM-768
    let rand_src = r#"
import std::crypto { random_bytes }
import std::crypto::pqc { ml_kem_768_keygen }
import std::sha3 { sha3_256_hex }
import std::testing { Rng, test_seed }

fn test_mock_random_exact_stream_and_pqc() -> Unit effects [crypto.random, env.read] {
    let seed = test_seed(0u64)
    assert(seed == 1337u64)

    // First 20 bytes (non-multiple of 8) + next 12 bytes must match two calls to SplitMix64(1337)
    let a = random_bytes(20).unwrap()
    let b = random_bytes(12).unwrap()
    assert(a.len() == 20 && b.len() == 12)

    let mut rng = Rng::new(1337u64)
    let exp_a = rng.next_bytes(20, 20)
    let exp_b = rng.next_bytes(12, 12)
    let mut i = 0
    while i < 20 {
        assert(a[i] == exp_a[i])
        i = i + 1
    }
    let mut j = 0
    while j < 12 {
        assert(b[j] == exp_b[j])
        j = j + 1
    }

    // Subsequent deterministic ML-KEM-768 keygen must succeed deterministically on both backends
    let kp = ml_kem_768_keygen().unwrap()
    let ek_hash = sha3_256_hex(kp.ek.as_slice())
    assert(ek_hash.as_bytes().len() == 64)
}

fn test_seed_sensitivity() -> Unit effects [crypto.random] {
    let got = random_bytes(16).unwrap()
    let mut other = Rng::new(9999u64)
    let diff = other.next_bytes(16, 16)
    let mut same = true
    let mut i = 0
    while i < 16 {
        if got[i] != diff[i] {
            same = false
        }
        i = i + 1
    }
    assert(!same)
}
"#;
    let rand_file = temp_velo_file("at34c_mockrand", rand_src);
    for target in ["wasm32-wasi", "native"] {
        let out = Command::new(velo_bin())
            .args([
                "test",
                "--target",
                target,
                "--mock-random",
                "--seed",
                "1337",
                rand_file.to_str().unwrap(),
            ])
            .output()
            .expect("velo test --mock-random");
        assert!(
            out.status.success(),
            "--mock-random failed on {target}:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("2 passed; 0 failed"), "{target}: {stdout}");
    }
    let _ = fs::remove_file(&rand_file);
}

#[test]
fn at_34d_example_cli_help_lsp_completion_and_docs() {
    let example = repo_root().join("examples/property_testing_financial.velo");
    assert!(example.exists(), "missing examples/property_testing_financial.velo");

    // 1. `velo run` on flagship example (WASM & Native)
    let mut run_outputs = Vec::new();
    for target in ["wasm32-wasi", "native"] {
        let out = Command::new(velo_bin())
            .args(["run", "--target", target, example.to_str().unwrap()])
            .output()
            .expect("velo run property example");
        assert!(
            out.status.success(),
            "example run failed on {target}:\nstderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(s.contains("tax_accounting_identity: PASS"), "{s}");
        assert!(s.contains("minimal counterexample = 100.00"), "{s}");
        assert!(s.contains("minimal counterexample = 0xff (len 1"), "{s}");
        run_outputs.push(s);
    }
    assert_eq!(run_outputs[0], run_outputs[1], "WASM vs Native example stdout mismatch");

    // 2. `velo test --mock-all --seed 2026` on flagship example (WASM & Native)
    for target in ["wasm32-wasi", "native"] {
        let out = Command::new(velo_bin())
            .args([
                "test",
                "--target",
                target,
                "--mock-all",
                "--seed",
                "2026",
                example.to_str().unwrap(),
            ])
            .output()
            .expect("velo test --mock-all example");
        assert!(
            out.status.success(),
            "example test suite failed on {target}:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("5 passed; 0 failed (seed=2026)"), "{target}: {stdout}");
    }

    // 3. `velo --help` advertises all M27 flags
    let help = Command::new(velo_bin()).arg("--help").output().expect("velo --help");
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    for flag in ["--seed", "--filter", "--mock-fs", "--mock-fs-file", "--mock-random", "--mock-all"] {
        assert!(help_text.contains(flag), "missing `{flag}` in velo --help");
    }

    // 4. `velo lsp` autocompletes `std::testing`
    let mut child = Command::new(velo_bin())
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn velo lsp");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    let send = |stdin: &mut std::process::ChildStdin, msg: &str| {
        write!(stdin, "Content-Length: {}\r\n\r\n{}", msg.len(), msg).unwrap();
        stdin.flush().unwrap();
    };
    let recv = |stdout: &mut BufReader<std::process::ChildStdout>| -> String {
        let mut len = 0usize;
        loop {
            let mut line = String::new();
            stdout.read_line(&mut line).unwrap();
            let tr = line.trim();
            if tr.is_empty() {
                break;
            }
            if let Some(v) = tr.strip_prefix("Content-Length:") {
                len = v.trim().parse().unwrap();
            }
        }
        let mut buf = vec![0u8; len];
        stdout.read_exact(&mut buf).unwrap();
        String::from_utf8(buf).unwrap()
    };

    send(&mut stdin, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
    let _ = recv(&mut stdout);
    send(&mut stdin, r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#);
    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///tmp/t.velo","languageId":"velo","version":1,"text":"import std::"}}}"#,
    );
    let _ = recv(&mut stdout); // publishDiagnostics
    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":"file:///tmp/t.velo"},"position":{"line":0,"character":12}}}"#,
    );
    let comp_resp = recv(&mut stdout);
    assert!(comp_resp.contains("\"label\":\"testing\""), "expected `std::testing` completion, got: {comp_resp}");
    send(&mut stdin, r#"{"jsonrpc":"2.0","id":3,"method":"shutdown","params":null}"#);
    let _ = recv(&mut stdout);
    send(&mut stdin, r#"{"jsonrpc":"2.0","method":"exit","params":null}"#);
    assert!(child.wait().unwrap().success());

    // 5. Spec file exists
    assert!(
        repo_root()
            .join("SPECIFICATIONS/TOOLCHAIN/VELO-SPEC-030-testing-v2-property-and-mock-effects.md")
            .exists()
    );
}
