//! Acceptance Tests AT-07, AT-08, AT-09, AT-10: Semantics, Mutability, Result, Evaluation Order.

use velo_acceptance_tests::compile_and_run;
use velo_diagnostics::DiagnosticPolicy;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;

#[test]
fn at_07_zero_implicit_numeric_conversions() {
    let src = r#"
fn take_dec(x: Decimal) -> Unit {}
fn main() -> Unit {
    let a: Int32 = 10
    let b: Int64 = a
    let f: Float64 = 0.5f64
    let sum = 0.1 + f
    take_dec(f)
}
"#;
    let chk = check_source("at07.velo", src, CompileOptions::default());
    assert!(!chk.succeeded());
    let e0302_count = chk
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0302")
        .count();
    assert_eq!(e0302_count, 3);
}

#[test]
fn at_08_immutability_default_and_explicit_mutability() {
    let bad = "fn main() -> Unit {\n    let x = 1\n    x = 2\n}\n";
    let chk = check_source("at08_bad.velo", bad, CompileOptions::default());
    assert!(!chk.succeeded());
    assert!(chk.diagnostics.items().iter().any(|d| d.code == "E0401"));

    let good = r#"
fn main() -> Unit effects [io.stdout] {
    let mut acc = 0
    let mut i = 1
    while i <= 5 {
        acc = acc + i
        i = i + 1
    }
    assert(acc == 15)
    print(acc)
}
"#;
    let out = compile_and_run("at08_mut", good, CompileOptions::default());
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "15\n");
}

#[test]
fn at_09_mandatory_result_warning_deny_and_explicit_discard() {
    let warn_src = r#"
fn compute() -> Result<Int64, Error> {
    return Ok(7)
}
fn main() -> Unit {
    compute()
    let _ = compute()
}
"#;
    let w = check_source("at09_warn.velo", warn_src, CompileOptions::default());
    assert!(w.succeeded());
    assert_eq!(w.diagnostics.warning_count(), 2);

    let denied = check_source(
        "at09_deny.velo",
        warn_src,
        CompileOptions {
            opt_level: OptLevel::O1,
            policy: DiagnosticPolicy {
                deny_unused_result: true,
                deny_warnings: false,
            },
            ..CompileOptions::default()
        },
    );
    assert!(!denied.succeeded());
    assert_eq!(denied.diagnostics.error_count(), 2);

    let clean_src = r#"
fn compute() -> Result<Int64, Error> {
    return Ok(7)
}
fn main() -> Unit {
    discard(compute())
    compute().discard()
}
"#;
    let clean = check_source(
        "at09_clean.velo",
        clean_src,
        CompileOptions {
            opt_level: OptLevel::O1,
            policy: DiagnosticPolicy {
                deny_unused_result: true,
                deny_warnings: true,
            },
            ..CompileOptions::default()
        },
    );
    assert!(clean.succeeded());
    assert_eq!(clean.diagnostics.warning_count(), 0);
}

#[test]
fn at_10_deterministic_left_to_right_evaluation_order() {
    // Even though `*` binds tighter than `+`, VELO evaluates `step(1)`, then `step(2)`, then `step(3)`!
    let src = r#"
fn step(n: Int64) -> Int64 effects [io.stdout] {
    print(n)
    return n
}

fn combine(a: Int64, b: Int64, c: Int64) -> Int64 {
    return a * 100 + b * 10 + c
}

fn main() -> Unit effects [io.stdout] {
    let r1 = step(1) + step(2) * step(3)
    assert(r1 == 7)
    let r2 = combine(step(4), step(5), step(6))
    assert(r2 == 456)
}
"#;
    let out = compile_and_run("at10_eval_order", src, CompileOptions::default());
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "1\n2\n3\n4\n5\n6\n"
    );
}

#[test]
fn short_circuit_logical_operators_skip_rhs_when_determined() {
    let src = r#"
fn boom() -> Bool effects [io.stdout] {
    print("SHOULD NOT PRINT")
    return true
}

fn main() -> Unit effects [io.stdout] {
    let a = false && boom()
    let b = true || boom()
    assert(!a)
    assert(b)
    print("OK")
}
"#;
    let out = compile_and_run("short_circuit", src, CompileOptions::default());
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "OK\n");
}
