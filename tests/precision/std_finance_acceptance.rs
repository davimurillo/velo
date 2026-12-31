//! Acceptance tests for `std::finance`: totals that add up, configurable scale, input validation,
//! and the status codes behind `DecimalError::<Variant>`.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::CompileOptions;

fn run(name: &str, imports: &str, body: &str) -> std::process::Output {
    let src = format!(
        "{imports}\nfn main() -> Result<Unit, Error> effects [io.stdout] {{\n{body}\n    return Ok(())\n}}\n"
    );
    assert_wasm_and_native_parity(name, &src, CompileOptions::default())
}

fn stdout(name: &str, imports: &str, body: &str) -> String {
    let out = run(name, imports, body);
    assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

const SPLIT: &str = "import std::finance { split_exact }\n";

#[test]
fn split_exact_parts_always_add_up_to_the_total() {
    for (total, count, scale, expected) in [
        ("100.00", 3, 2, "33.34\n33.33\n33.33\n"),
        ("-100.00", 3, 2, "-33.34\n-33.33\n-33.33\n"),
        ("0.01", 3, 2, "0.01\n0.00\n0.00\n"),
        ("1000.0", 7, 0, "143\n143\n143\n143\n143\n143\n142\n"),
        ("10.000", 3, 3, "3.334\n3.333\n3.333\n"),
    ] {
        let body = format!(
            "    let mut sum = 0.0\n    for p in split_exact({total}, {count}, {scale}).unwrap() {{\n        print(p)\n        sum = sum + p\n    }}\n    assert(sum == {total})"
        );
        assert_eq!(stdout("split_exact", SPLIT, &body), expected, "{total} / {count}");
    }
}

#[test]
fn split_exact_adds_up_over_many_totals_and_counts() {
    let body = r#"    let mut units = -250
    while units <= 250 {
        let total = Decimal::from_i64(units) * 0.01
        let mut count = 1
        while count <= 13 {
            let parts = split_exact(total, count, 2).unwrap()
            assert(parts.len() == count)
            let mut sum = 0.0
            for p in parts {
                sum = sum + p
            }
            assert(sum == total)
            let gap = parts[0] - parts[count - 1]
            assert(gap <= 0.01 && gap >= -0.01)
            count = count + 1
        }
        units = units + 7
    }
    print("ok")"#;
    assert_eq!(stdout("split_exact_many", SPLIT, body), "ok\n");
}

#[test]
fn tax_and_discount_respect_the_scale() {
    let imports = "import std::finance { TaxMode, compute_tax, compute_tax_scaled, apply_discount, apply_discount_scaled }\n";
    let body = r#"    let a = compute_tax(10.005, 0.18, TaxMode::Exclusive, RoundingMode::HALF_EVEN).unwrap()
    print(a.net)
    print(a.tax)
    print(a.gross)
    let yen = compute_tax_scaled(1001.0, 0.10, TaxMode::Exclusive, 0, RoundingMode::HALF_EVEN).unwrap()
    print(yen.gross)
    let kwd = compute_tax_scaled(10.000, 0.05, TaxMode::Inclusive, 3, RoundingMode::HALF_EVEN).unwrap()
    print(kwd.net)
    print(kwd.tax)
    assert(kwd.net + kwd.tax == kwd.gross)
    print(apply_discount(100.00, 1.0, RoundingMode::HALF_EVEN).unwrap())
    print(apply_discount_scaled(999.0, 0.15, 0, RoundingMode::HALF_EVEN).unwrap())"#;
    assert_eq!(
        stdout("finance_scale", imports, body),
        "10.00\n1.80\n11.80\n1101\n9.524\n0.476\n0.00\n849\n"
    );
}

/// `DecimalError::<Variant>` used to compile to status 0, hiding the cause of the error.
#[test]
fn invalid_inputs_report_the_documented_status() {
    let imports = "import std::finance { TaxMode, compute_tax, apply_discount, split_installment, split_exact }\n";
    for (call, status) in [
        ("split_exact(1.00, 0, 2)", 2),
        ("split_exact(1.00, -1, 2)", 5),
        ("split_exact(1.005, 2, 2)", 4),
        ("split_exact(1.00, 2, 39)", 4),
        ("split_installment(1.00, 0, RoundingMode::DOWN)", 2),
        ("split_installment(1.00, -3, RoundingMode::DOWN)", 5),
        ("apply_discount(1.00, 1.5, RoundingMode::DOWN)", 5),
        ("apply_discount(1.00, -0.1, RoundingMode::DOWN)", 5),
        ("compute_tax(1.00, -0.1, TaxMode::Exclusive, RoundingMode::DOWN)", 5),
    ] {
        let out = run("finance_status", imports, &format!("    let _ = {call}.unwrap()"));
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{call}");
        assert!(err.contains(&format!("VELO runtime error: status {status}")), "{call}: {err}");
    }
}
