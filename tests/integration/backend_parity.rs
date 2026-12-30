//! Cross-Backend Bit-for-Bit Parity Suite: WebAssembly/WASI vs LLVM Native (M5).

use std::fs;
use std::path::PathBuf;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, Profile};
use velo_optimizer::OptLevel;
use velo_rt_abi::AbiStatus;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn parity_all_reference_examples_wasm_vs_llvm_native() {
    let root = repo_root();
    for rel in [
        "examples/hello.velo",
        "examples/decimal_exact.velo",
        "examples/money_safety.velo",
        "examples/ownership_and_try.velo",
        "examples/structs_and_impl.velo",
        "examples/enums_and_match.velo",
        "examples/stdlib_finance.velo",
        "examples/collections_and_for.velo",
        "examples/generics_and_traits.velo",
        "examples/closures_and_slices.velo",
        "examples/hashmap_and_text.velo",
        "examples/structured_concurrency.velo",
        "examples/bytes_and_sha256.velo",
        "examples/box_slices_and_hashset.velo",
        "examples/os_io_and_csprng.velo",
        "examples/self_host_mini_compiler.velo",
        "examples/pqc_ml_kem_768.velo",
        "examples/pqc_sealed_envelope.velo",
        "examples/pqc_ml_dsa_65.velo",
        "examples/pqc_financial_vault.velo",
    ] {
        let src = fs::read_to_string(root.join(rel)).expect("read example");
        for opt_level in [OptLevel::O0, OptLevel::O1] {
            let out = assert_wasm_and_native_parity(
                rel,
                &src,
                CompileOptions {
                    opt_level,
                    ..CompileOptions::default()
                },
            );
            assert!(out.status.success(), "{rel} failed at {opt_level:?}");
        }
    }

    // Systems-profile reference example (M20: unsafe, raw pointers, Arena, zeroize, ct_*)
    let sys_rel = "examples/systems_arena_and_crypto.velo";
    let sys_src = fs::read_to_string(root.join(sys_rel)).expect("read systems example");
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            sys_rel,
            &sys_src,
            CompileOptions {
                profile: Profile::Systems,
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "{sys_rel} failed at {opt_level:?}");
    }
}

#[test]
fn parity_all_six_rounding_modes_high_precision_and_eval_order() {
    let src = r#"
fn id(x: Decimal) -> Decimal { return x }
fn step(n: Int64) -> Int64 effects [io.stdout] {
    print(n)
    return n
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // Left-to-right evaluation order
    let e = step(1) + step(2) * step(3)
    assert(e == 7)

    // All 6 rounding modes on positive & negative ties
    print(id(2.5).round(0, RoundingMode::HALF_UP).unwrap())
    print(id(-2.5).round(0, RoundingMode::HALF_UP).unwrap())
    print(id(2.5).round(0, RoundingMode::HALF_EVEN).unwrap())
    print(id(3.5).round(0, RoundingMode::HALF_EVEN).unwrap())
    print(id(-2.5).round(0, RoundingMode::HALF_EVEN).unwrap())
    print(id(2.9).round(0, RoundingMode::DOWN).unwrap())
    print(id(-2.9).round(0, RoundingMode::DOWN).unwrap())
    print(id(2.1).round(0, RoundingMode::UP).unwrap())
    print(id(-2.1).round(0, RoundingMode::UP).unwrap())
    print(id(-2.1).round(0, RoundingMode::FLOOR).unwrap())
    print(id(-2.9).round(0, RoundingMode::CEILING).unwrap())

    // 32-digit exact decimal arithmetic
    let huge = id(12345678901234567890123456.789012)
    print(huge + id(0.210988))
    print(huge.div_round(id(3.0), 4, RoundingMode::HALF_EVEN).unwrap())

    return Ok(())
}
"#;
    let out = assert_wasm_and_native_parity(
        "parity_rounding_and_eval",
        src,
        CompileOptions {
            opt_level: OptLevel::O0,
            ..CompileOptions::default()
        },
    );
    assert!(out.status.success());
}

#[test]
fn parity_overflow_trap_returns_identical_abi_status_in_wasm_and_native() {
    let overflow_src = r#"
fn add_dyn(a: Decimal, b: Decimal) -> Decimal {
    return a + b
}
fn main() -> Unit {
    let max_val = 99999999999999999999999999999999999999.0
    let _boom = add_dyn(max_val, 1.0)
}
"#;
    let out = assert_wasm_and_native_parity(
        "parity_overflow_trap",
        overflow_src,
        CompileOptions {
            opt_level: OptLevel::O0,
            ..CompileOptions::default()
        },
    );
    assert_eq!(out.status.code(), Some(AbiStatus::Overflow as i32));
}
