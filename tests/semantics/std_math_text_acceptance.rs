//! Acceptance tests for the generic `std::math` functions and CSV quoting in `std::text`: same
//! output from Stage 0 (WASM and native) and from programs compiled by `veloc`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, RunCapabilities, run_wasm_with_caps};

const MATH_AND_CSV: &str = r##"import std::math { abs, min, max, clamp, abs_i64, min_dec, max_i64, clamp_dec }
import std::text { split_csv_line, parse_decimal_csv }

fn show(line: String) -> Unit effects [io.stdout] {
    for f in split_csv_line(line) {
        print("[" + f + "]")
    }
    print("--")
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(abs(-3))
    print(abs(-2.50))
    print(abs(0.00))
    print(min(3, 2))
    print(min(1.50, 2.0))
    print(max(7u8, 9u8) == 9u8)
    print(clamp(600.00, 10.00, 500.00))
    print(clamp(-5, 0, 10))
    print(abs_i64(-9))
    print(min_dec(1.0, 0.5))
    print(max_i64(1, 2))
    print(clamp_dec(1.0, 2.0, 3.0))
    show("a,\"b,c\",d")
    show(" a , \" b \" , c ")
    show("\"di \"\"hola\"\"\",x")
    show("\"\",,\"\"")
    show("ñandú,\"año, €\"")
    show("5\" pipe,x")
    show("\"open,x")
    show("a,b, c ")
    show("")
    print(parse_decimal_csv("\"1.25\", 2.50")?.len())
    return Ok(())
}
"##;

const MATH_AND_CSV_OUTPUT: &str = r##"3
2.50
0.00
2
1.50
true
500.00
0
9
0.5
2
2.0
[a]
[b,c]
[d]
--
[a]
[ b ]
[c]
--
[di "hola"]
[x]
--
[]
[]
[]
--
[ñandú]
[año, €]
--
[5" pipe]
[x]
--
[open,x]
--
[a]
[b]
[c]
--
[]
--
2
"##;

/// Programs whose own functions share a name with a generic of `std::math`, and their output.
/// `veloc` used to resolve generics by bare name, so `min_i64` could call the user's `min`.
const NAME_COLLISIONS: [(&str, &str); 4] = [
    (
        r##"import std::math { min_i64, clamp_dec }

fn min<T>(a: T, b: T) -> T {
    return b
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(min(3, 8))
    print(min_i64(3, 8))
    print(clamp_dec(5.0, 1.0, 2.0))
    return Ok(())
}
"##,
        "8\n3\n2.0\n",
    ),
    (
        r##"import std::math { min_i64, clamp_dec }

fn min(a: Int64, b: Int64) -> Int64 {
    return a + b
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(min(3, 8))
    print(min_i64(3, 8))
    print(clamp_dec(5.0, 1.0, 2.0))
    return Ok(())
}
"##,
        "11\n3\n2.0\n",
    ),
    (
        r##"import std::math { min_i64, clamp_dec }

pub fn min<T>(a: T, b: T) -> T {
    return b
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(min(3, 8))
    print(min_i64(3, 8))
    print(clamp_dec(5.0, 1.0, 2.0))
    return Ok(())
}
"##,
        "8\n3\n2.0\n",
    ),
    (
        r##"import std::math { min, clamp_i64 }

fn abs<T>(x: T) -> T {
    return x
}

fn clamp(x: Int64) -> Int64 {
    return x + 1
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(min(3, 8))
    print(min(3.5, 1.5))
    print(abs(-4))
    print(clamp(4))
    print(clamp_i64(9, 1, 5))
    return Ok(())
}
"##,
        "3\n1.5\n-4\n5\n5\n",
    ),
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

#[test]
fn generic_math_and_quoted_csv_match_between_wasm_and_native() {
    let out = assert_wasm_and_native_parity("std_math_text", MATH_AND_CSV, CompileOptions::default());
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), MATH_AND_CSV_OUTPUT);
}

#[test]
fn user_functions_do_not_collide_with_std_math() {
    for (src, expected) in NAME_COLLISIONS {
        let out = assert_wasm_and_native_parity("std_math_names", src, CompileOptions::default());
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{src}");
    }
}

#[test]
fn veloc_compiles_the_same_programs_with_the_same_output() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("velo_std_math_text_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let veloc = dir.join("veloc.wasm");
    let build = Command::new(root.join("target/debug/velo"))
        .arg("build")
        .arg(root.join("veloc/src/main.velo"))
        .arg("-o")
        .arg(&veloc)
        .output()
        .expect("build veloc");
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));

    let programs = NAME_COLLISIONS.into_iter().chain([(MATH_AND_CSV, MATH_AND_CSV_OUTPUT)]);
    for (i, (src, expected)) in programs.enumerate() {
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
        let out = run_wasm_with_caps(&output, &RunCapabilities::default()).expect("run program");
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{src}");
    }
    let _ = fs::remove_dir_all(&dir);
}
