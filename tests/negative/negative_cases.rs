//! Negative Test Suite: Invalid programs that MUST be rejected with structured diagnostics.

use velo_driver::{CompileOptions, DiagnosticFormat, check_source};

#[test]
fn at_02_lexer_and_parser_multi_error_recovery_and_json_output() {
    let bad = r#"
fn broken() -> Unit {
    let s = "unterminated
    let a =
    let b = 0.1
    assert( )
}
"#;
    let res = check_source("broken.velo", bad, CompileOptions::default());
    assert!(!res.succeeded());
    assert!(res.diagnostics.error_count() >= 3);

    let json = res.render_diagnostics(DiagnosticFormat::Json);
    assert!(json.starts_with('['));
    assert!(json.ends_with(']'));
    assert!(json.contains("\"code\":\"E0001\""));
    assert!(json.contains("\"file\":\"broken.velo\""));
}

#[test]
fn rejects_decimal_slash_and_invalid_fixed_decimal_params() {
    let bad = r#"
fn main() -> Unit {
    let a: Decimal<39, 2> = 1.0
    let b: Decimal<4, 5> = 1.0
    let c: Decimal<5, 2> = 1234.56
    let d = 1.0 / 3.0
}
"#;
    let res = check_source("bad_dec.velo", bad, CompileOptions::default());
    assert!(!res.succeeded());
    let codes: Vec<&str> = res.diagnostics.items().iter().map(|d| d.code).collect();
    assert!(codes.contains(&"E0307"));
    assert!(codes.contains(&"E0308"));
    assert!(codes.contains(&"E0305"));
}

#[test]
fn rejects_undefined_symbol_and_wrong_arity() {
    let bad = r#"
fn add(a: Int64, b: Int64) -> Int64 {
    return a + b
}
fn main() -> Unit {
    let x = add(1)
    let y = ghost
}
"#;
    let res = check_source("bad_call.velo", bad, CompileOptions::default());
    assert!(!res.succeeded());
    let codes: Vec<&str> = res.diagnostics.items().iter().map(|d| d.code).collect();
    assert!(codes.contains(&"E0303"));
    assert!(codes.contains(&"E0201"));
}
