//! Acceptance tests for `.to_string()`, the wider `std::math` and `std::random` (`VELO-SPEC-043`).
//! Expected `std::math` and `std::text` values were computed with Python, not with VELO.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, RunCapabilities, run_wasm_with_caps};

const MATH: &str = include_str!("fixtures/std_math_values.velo");
const MATH_OUTPUT: &str = include_str!("fixtures/std_math_values.txt");

const TEXT: &str = include_str!("fixtures/std_text_values.velo");
const TEXT_OUTPUT: &str = include_str!("fixtures/std_text_values.txt");

const TRIG: &str = include_str!("fixtures/std_trig_values.velo");
const TRIG_OUTPUT: &str = include_str!("fixtures/std_trig_values.txt");

/// `T` inferred from a tuple field, directly, through a reference and after `?`.
const TUPLE_FIELD: &str = r#"import std::math { abs, max }

fn pair() -> Result<(Decimal, Int64), DecimalError> {
    return Ok((-2.5, -7))
}

fn second(p: &(Decimal, Int64)) -> Int64 {
    return abs(p.1)
}

fn main() -> Result<Unit, DecimalError> effects [io.stdout] {
    let p = pair()?
    print(abs(p.0))
    print(second(&p))
    print(max(pair()?.1, 3))
    return Ok(())
}
"#;
const TUPLE_FIELD_OUTPUT: &str = "2.5\n7\n3\n";

const RANDOM: &str = r#"import std::random { Random, choice, random_int, shuffle }

fn main() -> Result<Unit, Error> effects [io.stdout, crypto.random] {
    // Known SplitMix64 outputs for seed 0
    let mut r = Random::from_seed(0u64)
    print(r.next_u64())
    print(r.next_u64())

    // 60,000 dice rolls: every face near 10,000 (5 sigma is about 456)
    let mut faces = [0, 0, 0, 0, 0, 0]
    let mut i = 0
    while i < 60000 {
        let f = r.int(1, 6) - 1
        faces[f] = faces[f] + 1
        i = i + 1
    }
    for n in faces { print(n > 9500 && n < 10500) }

    // Shuffling keeps every item, and the first one lands everywhere equally
    let mut first = 0
    i = 0
    while i < 30000 {
        let mut v = ["a", "b", "c"]
        shuffle(&mut r, &mut v)
        assert(v[0] != v[1] && v[1] != v[2] && v[0] != v[2])
        if v[0] == "a" { first = first + 1 }
        i = i + 1
    }
    print(first > 9500 && first < 10500)

    i = 0
    while i < 2000 {
        let d = r.decimal(-1.005, 2.5, 2).unwrap()
        assert(d >= -1.00 && d <= 2.50 && d.round(2, RoundingMode::DOWN).unwrap() == d)
        i = i + 1
    }
    print(r.int(5, 5) + r.int(9, 2))
    print(r.decimal(0.001, 0.009, 2).is_err())
    print(r.decimal(0.0, 1.0, 19).is_err())
    print(choice(&mut r, Vec::<Int64>::new().as_slice()).is_none())
    let mut empty = Vec::<Int64>::new()
    shuffle(&mut r, &mut empty)
    print(empty.len())
    let d = random_int(1, 6)?
    print(d >= 1 && d <= 6)
    return Ok(())
}
"#;
const RANDOM_OUTPUT: &str = "16294208416658607535\n7960286522194355700\n\
    true\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\n14\ntrue\ntrue\ntrue\n0\ntrue\n";

/// User functions named like functions the module uses internally.
const NAMES: &str = r#"import std::math { average, sqrt }
import std::random { Random, choice }

fn sum(a: Int64) -> Int64 {
    return a + 100
}

fn pow(a: Int64) -> Int64 {
    return a + 1
}

fn abs(a: Int64) -> Int64 {
    return a
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(average([1.0, 2.0].as_slice(), 2, RoundingMode::DOWN).unwrap())
    print(sqrt(2.0, 5, RoundingMode::DOWN).unwrap())
    print(sum(1) + pow(1) + abs(-3))
    return Ok(())
}
"#;
const NAMES_OUTPUT: &str = "1.50\n1.41421\n100\n";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn velo() -> Command {
    Command::new(repo_root().join("target/debug/velo"))
}

fn random_allowed() -> RunCapabilities {
    RunCapabilities { allow_random: true, ..RunCapabilities::default() }
}

#[test]
fn math_text_and_to_string_match_reference_values() {
    let out = assert_wasm_and_native_parity("std_math_values", MATH, CompileOptions::default());
    assert_eq!(String::from_utf8_lossy(&out.stdout), MATH_OUTPUT);
    let out = assert_wasm_and_native_parity("std_text_values", TEXT, CompileOptions::default());
    assert_eq!(String::from_utf8_lossy(&out.stdout), TEXT_OUTPUT);
    let out = assert_wasm_and_native_parity("std_trig_values", TRIG, CompileOptions::default());
    assert_eq!(String::from_utf8_lossy(&out.stdout), TRIG_OUTPUT);
    let out = assert_wasm_and_native_parity("std_tuple_field", TUPLE_FIELD, CompileOptions::default());
    assert_eq!(String::from_utf8_lossy(&out.stdout), TUPLE_FIELD_OUTPUT);
    let out = assert_wasm_and_native_parity("std_names", NAMES, CompileOptions::default());
    assert_eq!(String::from_utf8_lossy(&out.stdout), NAMES_OUTPUT);
}

#[test]
fn random_is_uniform_repeatable_and_needs_permission() {
    let dir = std::env::temp_dir().join(format!("velo_std_random_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("random.velo");
    fs::write(&src, RANDOM).unwrap();
    for target in ["wasm32-wasi", "native"] {
        let out = velo()
            .args(["run", "--allow-random", "--target", target])
            .arg(&src)
            .output()
            .expect("velo run");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), RANDOM_OUTPUT, "{target}");
    }
    let denied = velo().arg("run").arg(&src).output().expect("velo run");
    assert!(!denied.status.success());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn veloc_compiles_the_same_programs_with_the_same_output() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("velo_std_random_veloc_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let veloc = dir.join("veloc.wasm");
    let build = velo()
        .arg("build")
        .arg(root.join("veloc/src/main.velo"))
        .arg("-o")
        .arg(&veloc)
        .output()
        .expect("build veloc");
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));

    let programs = [
        (MATH, MATH_OUTPUT),
        (TEXT, TEXT_OUTPUT),
        (TRIG, TRIG_OUTPUT),
        (TUPLE_FIELD, TUPLE_FIELD_OUTPUT),
        (RANDOM, RANDOM_OUTPUT),
        (NAMES, NAMES_OUTPUT),
    ];
    for (i, (src, expected)) in programs.into_iter().enumerate() {
        let input = dir.join(format!("p{i}.velo"));
        let output = dir.join(format!("p{i}.wasm"));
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
        let compiled = run_wasm_with_caps(&veloc, &caps).expect("run veloc");
        assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stdout));
        let out = run_wasm_with_caps(&output, &random_allowed()).expect("run program");
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
    }
    let _ = fs::remove_dir_all(&dir);
}
