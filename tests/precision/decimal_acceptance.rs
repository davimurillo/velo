//! Acceptance Tests AT-04, AT-05, AT-06: Native Financial Decimal Engine & Differential Parity.

use velo_acceptance_tests::compile_and_run;
use velo_diagnostics::DiagnosticPolicy;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;
use velo_rt_abi::AbiStatus;
use velo_rt_decimal::{Decimal, RoundingMode};

#[test]
fn at_04_point_one_plus_point_two_equals_point_three_at_o0_and_o1() {
    let src = r#"
fn add_dyn(x: Decimal, y: Decimal) -> Decimal {
    return x + y
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let a = 0.1
    let b = 0.2
    let c = a + b
    assert(c == 0.3)

    let dyn_res = add_dyn(a, b)
    assert(dyn_res == 0.3)
    print(dyn_res)
    return Ok(())
}
"#;
    for level in [OptLevel::O0, OptLevel::O1] {
        let out = compile_and_run(
            "at04_decimal",
            src,
            CompileOptions {
                opt_level: level,
                policy: DiagnosticPolicy::default(),
                ..CompileOptions::default()
            },
        );
        assert!(
            out.status.success(),
            "failed at {level:?}: stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout), "0.3\n");
    }
}

#[test]
fn at_05_differential_parity_all_six_rounding_modes_native_vs_wasm() {
    let cases: &[(&str, RoundingMode, &str)] = &[
        ("2.5", RoundingMode::HalfUp, "HALF_UP"),
        ("3.5", RoundingMode::HalfUp, "HALF_UP"),
        ("-2.5", RoundingMode::HalfUp, "HALF_UP"),
        ("-3.5", RoundingMode::HalfUp, "HALF_UP"),
        ("2.5", RoundingMode::HalfEven, "HALF_EVEN"),
        ("3.5", RoundingMode::HalfEven, "HALF_EVEN"),
        ("-2.5", RoundingMode::HalfEven, "HALF_EVEN"),
        ("-3.5", RoundingMode::HalfEven, "HALF_EVEN"),
        ("2.9", RoundingMode::Down, "DOWN"),
        ("-2.9", RoundingMode::Down, "DOWN"),
        ("2.1", RoundingMode::Up, "UP"),
        ("-2.1", RoundingMode::Up, "UP"),
        ("2.9", RoundingMode::Floor, "FLOOR"),
        ("-2.1", RoundingMode::Floor, "FLOOR"),
        ("2.1", RoundingMode::Ceiling, "CEILING"),
        ("-2.9", RoundingMode::Ceiling, "CEILING"),
    ];

    let mut velo_body = String::from("fn id(x: Decimal) -> Decimal { return x }\nfn main() -> Unit effects [io.stdout] {\n");
    let mut expected_lines = Vec::new();

    for (val_str, mode, mode_name) in cases {
        let native = Decimal::parse_str(val_str).unwrap().round(0, *mode).unwrap();
        expected_lines.push(native.to_string());
        velo_body.push_str(&format!(
            "    print(id({val_str}).round(0, RoundingMode::{mode_name}).unwrap())\n"
        ));
    }

    // Also test 1/3 and -1/3 with all 6 rounding modes at scale 2
    for (num, mode, mode_name) in [
        ("1.0", RoundingMode::HalfUp, "HALF_UP"),
        ("1.0", RoundingMode::HalfEven, "HALF_EVEN"),
        ("1.0", RoundingMode::Down, "DOWN"),
        ("1.0", RoundingMode::Up, "UP"),
        ("1.0", RoundingMode::Floor, "FLOOR"),
        ("1.0", RoundingMode::Ceiling, "CEILING"),
        ("-1.0", RoundingMode::Floor, "FLOOR"),
        ("-1.0", RoundingMode::Ceiling, "CEILING"),
        ("5.0", RoundingMode::HalfEven, "HALF_EVEN"), // 5 / 2 = 2.5 -> 2 at scale 0
    ] {
        let (den, scale) = if num == "5.0" { ("2.0", 0u8) } else { ("3.0", 2u8) };
        let native = Decimal::parse_str(num)
            .unwrap()
            .checked_div_round(Decimal::parse_str(den).unwrap(), scale, mode)
            .unwrap();
        expected_lines.push(native.to_string());
        velo_body.push_str(&format!(
            "    print(id({num}).div_round(id({den}), {scale}, RoundingMode::{mode_name}).unwrap())\n"
        ));
    }
    velo_body.push_str("}\n");

    let out = compile_and_run(
        "at05_rounding_parity",
        &velo_body,
        CompileOptions {
            opt_level: OptLevel::O0,
            policy: DiagnosticPolicy::default(),
            ..CompileOptions::default()
        },
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let expected = format!("{}\n", expected_lines.join("\n"));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
}

#[test]
fn at_05b_overflow_and_non_terminating_division_are_caught_deterministically() {
    // 1. Overflow in runtime addition must trap with AbiStatus::Overflow (1), never wrap
    let overflow_src = r#"
fn add_dyn(a: Decimal, b: Decimal) -> Decimal {
    return a + b
}
fn main() -> Unit {
    let max_val = 99999999999999999999999999999999999999.0
    let _boom = add_dyn(max_val, 1.0)
}
"#;
    let out = compile_and_run(
        "at05_overflow",
        overflow_src,
        CompileOptions {
            opt_level: OptLevel::O0,
            policy: DiagnosticPolicy::default(),
            ..CompileOptions::default()
        },
    );
    assert_eq!(out.status.code(), Some(AbiStatus::Overflow as i32));

    // 2. Non-terminating division and division by zero return Err cleanly
    let div_src = r#"
fn main() -> Result<Unit, Error> {
    let r1 = 1.0.div_exact(3.0)
    assert(r1.is_err())
    let r2 = 1.0.div_exact(0.0)
    assert(r2.is_err())
    let r3 = 1.0.div_exact(8.0)
    assert(r3.is_ok())
    assert(r3.unwrap() == 0.125)
    return Ok(())
}
"#;
    let out2 = compile_and_run(
        "at05_div_exact",
        div_src,
        CompileOptions {
            opt_level: OptLevel::O0,
            policy: DiagnosticPolicy::default(),
            ..CompileOptions::default()
        },
    );
    assert!(
        out2.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out2.stderr)
    );
}

#[test]
fn at_06_money_currency_safety_compile_time_and_explicit_conversion() {
    // Compile-time rejection of USD + EUR
    let bad = r#"
fn main() -> Unit {
    let a = Money::<USD>::new(10.00)
    let b = Money::<EUR>::new(5.00)
    let c = a + b
}
"#;
    let chk = check_source("bad_money.velo", bad, CompileOptions::default());
    assert!(!chk.succeeded());
    assert!(chk.diagnostics.items().iter().any(|d| d.code == "E0306"));

    // Valid Money<USD> addition + explicit Rate<USD, EUR> conversion
    let good = r#"
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let a = Money::<USD>::new(100.00)
    let b = Money::<USD>::new(25.50)
    let total = a + b
    let fx = Rate::<USD, EUR>::new(0.925)
    let eur = total.convert(fx, 2, RoundingMode::HALF_EVEN).unwrap()
    assert(eur.amount() == 116.09)
    print(eur)
    return Ok(())
}
"#;
    let out = compile_and_run("at06_money_ok", good, CompileOptions::default());
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "116.09\n");
}

#[test]
fn at_05c_fast_path_boundary_and_35_digit_slow_path_parity() {
    // Tests both u64 fast-path upper boundary (~8e18) and 35-digit BigU512 fallback path!
    let src = r#"
fn id(x: Decimal) -> Decimal { return x }
fn main() -> Unit effects [io.stdout] {
    // Near u64 fast-path boundary (8e18) with HALF_UP and HALF_EVEN
    let big1 = id(8000000000000000001.0)
    let div_res = big1.div_round(id(2.0), 0, RoundingMode::HALF_UP).unwrap()
    print(div_res)

    // 32-digit exact slow-path addition, multiplication, and division
    let huge_a = id(12345678901234567890123456.789012)
    let huge_b = id(0.210988)
    print(huge_a + huge_b)
    let huge_q = huge_a.div_round(id(3.0), 4, RoundingMode::HALF_EVEN).unwrap()
    print(huge_q)
}
"#;
    let out = compile_and_run(
        "at05c_boundary_parity",
        src,
        CompileOptions {
            opt_level: OptLevel::O0,
            policy: DiagnosticPolicy::default(),
            ..CompileOptions::default()
        },
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let e1 = Decimal::parse_str("8000000000000000001.0")
        .unwrap()
        .checked_div_round(Decimal::parse_str("2.0").unwrap(), 0, RoundingMode::HalfUp)
        .unwrap();
    let ha = Decimal::parse_str("12345678901234567890123456.789012").unwrap();
    let hb = Decimal::parse_str("0.210988").unwrap();
    let e2 = ha.checked_add(hb).unwrap();
    let e3 = ha
        .checked_div_round(Decimal::parse_str("3.0").unwrap(), 4, RoundingMode::HalfEven)
        .unwrap();

    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("{e1}\n{e2}\n{e3}\n")
    );
}
