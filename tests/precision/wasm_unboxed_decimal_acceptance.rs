//! Acceptance tests for unboxed `Decimal` arithmetic in the WASM backend (`VELO-SPEC-041`).
//!
//! The native backend does not share this code, so WASM/native parity checks every result.

use velo_acceptance_tests::{assert_wasm_and_native_parity, compile_and_run};
use velo_driver::CompileOptions;

fn parity(name: &str, source: &str) -> String {
    let out = assert_wasm_and_native_parity(name, source, CompileOptions::default());
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// AT-44a: a long ledger runs in constant memory. With boxed intermediates 30M iterations need
/// more than the 4 GiB a WASM module can address, and the program aborted.
#[test]
fn at44a_long_decimal_loop_runs_in_constant_memory() {
    let src = r#"
fn run_ledger(n: Int64) -> Decimal {
    let mut balance = 0.0000
    let mut unit = 0.10
    let tax_rate = 0.18
    let mut i = 1
    while i <= n {
        balance = balance + (unit + unit * tax_rate)
        unit = unit + 0.01
        i = i + 1
    }
    return balance
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(run_ledger(30000000))
    return Ok(())
}
"#;
    let out = compile_and_run("at44a", src, CompileOptions::default());
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "5310003363000.0000\n");
}

/// AT-44b: leaving the `i64` range mid-loop resumes on the exact engine without losing state.
#[test]
fn at44b_deoptimization_preserves_state_and_exactness() {
    let src = r#"
fn grow(start: Decimal, factor: Decimal, n: Int64) -> Decimal effects [io.stdout] {
    let mut x = start
    let mut sum = 0.00
    let mut steps = 0.0
    let mut i = 0
    while i < n {
        x = x * factor
        sum = sum + x - 0.25
        steps = steps + 1.0
        i = i + 1
    }
    print(sum)
    print(steps)
    return x
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(grow(3.0, 7.0, 30))
    print(grow(-3.0, 7.0, 30))
    print(4611686018427387903.0 + 0.1)
    return Ok(())
}
"#;
    let out = parity("at44b", src);
    // 3 * 7^30, and the sum of 3 * 7^k for k = 1..30 minus 30 * 0.25.
    assert!(out.contains("67618020872076774263589747."), "{out}");
    assert!(out.contains("-67618020872076774263589747."), "{out}");
    assert!(out.starts_with("78887691017422903307521360.5"), "{out}");
}

/// AT-44c: scales known only at run time (parameters, `Vec`, branches) and boxes requested by
/// generic code inside a loop.
#[test]
fn at44c_dynamic_scales_and_boxed_uses_match_native() {
    let src = r#"
fn mix(a: Decimal, b: Decimal, n: Int64) -> Decimal effects [io.stdout] {
    let mut acc = a
    let mut seen = [a]
    let mut i = 0
    while i < n {
        if acc < b {
            acc = acc + b * 1.5
        } else {
            acc = acc - 0.001
        }
        print(acc * 2.0)
        seen.push(acc + b)
        acc = seen[seen.len() - 1]
        i = i + 1
    }
    let m = Money::<USD>::new(acc) + Money::<USD>::new(a * b)
    return m.amount()
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(mix(1.0, 2.50, 4))
    print(mix(-0.12345678, 7.0, 4))
    print(mix(0.0, -3.3, 3))
    print(mix(99999999999999999999.99, 1.0, 3))
    return Ok(())
}
"#;
    parity("at44c", src);
}

/// AT-44d: the six rounding modes over signs, ties and scale shifts, plus a zero divisor.
#[test]
fn at44d_rounding_modes_match_native() {
    let mut src = String::from(
        "fn show(a: Decimal, b: Decimal) -> Unit effects [io.stdout] {\n    let mut t = 0.0\n",
    );
    for mode in ["HALF_UP", "HALF_EVEN", "DOWN", "UP", "FLOOR", "CEILING"] {
        for scale in [0, 2, 9, 30] {
            src += &format!(
                "    t = (a + 0.0).div_round(b, {scale}, RoundingMode::{mode}).unwrap()\n    print(t + 0.0)\n"
            );
        }
        src += &format!(
            "    t = (a * 1.0).round(1, RoundingMode::{mode}).unwrap()\n    print(t + 0.0)\n"
        );
    }
    src += "}\n\nfn main() -> Result<Unit, Error> effects [io.stdout] {\n";
    for (a, b) in [("2.5", "1.0"), ("3.5", "1.0"), ("10.00", "3.0"), ("0.25", "1.0"), ("0.0", "7.0")] {
        for (sa, sb) in [("", ""), ("-", ""), ("", "-"), ("-", "-")] {
            src += &format!("    show({sa}{a}, {sb}{b})\n");
        }
    }
    src += "    return Ok(())\n}\n";
    parity("at44d", &src);

    let zero = r#"
fn ratio(a: Decimal, b: Decimal) -> Decimal {
    let q = (a + 1.0).div_round(b - b, 2, RoundingMode::HALF_EVEN).unwrap()
    return q + 1.0
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    print(ratio(1.0, 2.0))
    return Ok(())
}
"#;
    let out = assert_wasm_and_native_parity("at44d_zero", zero, CompileOptions::default());
    assert!(!out.status.success());
}
