//! Regression tests: scale-specialized native `Decimal` helpers (`VELO-SPEC-039`) overflowed their
//! 64-bit scale factor when operand scales differed by 20 digits or more, and skipped the
//! 38-digit scale limit in products. Results were silently wrong in native `v0.8.0`.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::CompileOptions;

#[test]
fn distant_scales_add_and_subtract_exactly() {
    let src = r#"fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut a = 0.01
    let mut b = 0.000000000000000000000000000002
    print(a + b)
    print(b + a)
    print(a - b)
    let mut c = 0.00000000000000000003
    let mut d = 0.00000000000000000007
    print(c + d)
    return Ok(())
}
"#;
    let out = assert_wasm_and_native_parity("distant_scales", src, CompileOptions::default());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "0.010000000000000000000000000002\n\
         0.010000000000000000000000000002\n\
         0.009999999999999999999999999998\n\
         0.00000000000000000010\n"
    );
}

#[test]
fn product_beyond_the_maximum_scale_is_an_error_not_zero() {
    let src = r#"fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut a = 0.00000000000000000003
    let mut b = 0.00000000000000000007
    print(a * b)
    return Ok(())
}
"#;
    let out = assert_wasm_and_native_parity("scale_limit", src, CompileOptions::default());
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
}
