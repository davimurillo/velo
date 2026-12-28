//! Acceptance Tests AT-15 (VELO-SPEC-011, M8):
//! Algebraic Enums (ADT), First-Class `Option<T>`, Exhaustive `match`,
//! Exact `String` Equality, Ownership on ADTs, and Bit-for-Bit WASM vs LLVM Native Parity.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_diagnostics::DiagnosticPolicy;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;
use velo_rt_abi::AbiStatus;

#[test]
fn at_15a_enums_with_payloads_nested_structs_impl_and_match_parity() {
    let src = r#"
struct Receipt {
    id: Int64,
    amount: Money<USD>,
}

enum TxEvent {
    Created,
    Approved(Receipt),
    Adjusted(Decimal, Decimal),
    Rejected(String),
}

impl TxEvent {
    fn net_amount(&self) -> Decimal {
        return match self {
            TxEvent::Created => 0.00,
            TxEvent::Approved(r) => r.amount.amount(),
            TxEvent::Adjusted(base, delta) => base + delta,
            TxEvent::Rejected(_) => -1.00,
        }
    }
}

struct Envelope {
    seq: Int64,
    event: TxEvent,
}

fn early_return_match(e: &TxEvent) -> Int64 {
    match e {
        TxEvent::Created => { return 10 },
        TxEvent::Approved(r) => { return r.id },
        TxEvent::Adjusted(_, _) => { return 30 },
        TxEvent::Rejected(_) => { return 40 },
    }
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let r = Receipt { id: 77, amount: Money::<USD>::new(125.50) }
    let env1 = Envelope { seq: 1, event: TxEvent::Approved(r) }
    let env2 = Envelope { seq: 2, event: TxEvent::Adjusted(0.1, 0.2) }
    let env3 = Envelope { seq: 3, event: TxEvent::Rejected("FRAUD_BLOCK") }

    assert(env1.event.net_amount() == 125.50)
    assert(env2.event.net_amount() == 0.3)
    assert(env3.event.net_amount() == -1.00)
    assert(early_return_match(&env1.event) == 77)
    assert(early_return_match(&env2.event) == 30)
    assert(early_return_match(&env3.event) == 40)

    print(env1.event.net_amount())
    print(env2.event.net_amount())
    print(early_return_match(&env1.event))
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at15a_enums_adt",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success());
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "125.50\n0.3\n77\n"
        );
    }
}

#[test]
fn at_15b_option_result_primitives_match_string_eq_and_unwrap_none_trap_parity() {
    let src = r#"
struct Pair {
    a: Int64,
    b: Decimal,
}

fn maybe_pair(flag: Bool) -> Option<Pair> {
    if flag {
        return Some(Pair { a: 9, b: 2.50 })
    }
    return None
}

fn classify_int(n: Int64) -> String {
    return match n {
        -1 => "NEG_ONE",
        0 => "ZERO",
        42 => "ANSWER",
        _ => "OTHER",
    }
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. Option<Struct> + match + unwrap_or
    let some_p = maybe_pair(true)
    let none_p = maybe_pair(false)
    assert(some_p.is_some())
    assert(none_p.is_none())

    let v1 = match some_p {
        Some(p) => p.b,
        None => 0.0,
    }
    let v2 = match none_p {
        Some(p) => p.b,
        None => 9.99,
    }
    assert(v1 == 2.50)
    assert(v2 == 9.99)
    let def_p = none_p.unwrap_or(Pair { a: 5, b: 1.25 })
    assert(def_p.a == 5)
    assert(def_p.b == 1.25)

    // 2. Result match (Ok & Err)
    let ok_val = match 1.0.div_exact(4.0) {
        Ok(q) => q,
        Err(_) => 0.0,
    }
    let err_val = match 1.0.div_exact(3.0) {
        Ok(q) => q,
        Err(_) => 99.0,
    }
    assert(ok_val == 0.25)
    assert(err_val == 99.0)

    // 3. String exact equality (`==` / `!=`) and String/Int/Bool match
    let c1 = classify_int(-1)
    let c2 = classify_int(42)
    let c3 = classify_int(100)
    assert(c1 == "NEG_ONE")
    assert(c2 != "ZERO")
    assert(c3 == "OTHER")

    let rate = match c2 {
        "ANSWER" => 100,
        _ => 0,
    }
    let b_code = match true {
        true => 1,
        false => 0,
    }
    assert(rate == 100)
    assert(b_code == 1)

    print(v1)
    print(v2)
    print(ok_val)
    print(err_val)
    print(c1)
    print(rate)
    return Ok(())
}
"#;
    let out = assert_wasm_and_native_parity(
        "at15b_option_result_str_match",
        src,
        CompileOptions::default(),
    );
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "2.50\n9.99\n0.25\n99.0\nNEG_ONE\n100\n"
    );

    // Verify `None.unwrap()` traps deterministically with `AbiStatus::UnwrapNone` (10) in BOTH backends!
    let trap_src = r#"
fn main() -> Unit {
    let x: Option<Int64> = None
    let _boom = x.unwrap()
}
"#;
    let trap_out = assert_wasm_and_native_parity(
        "at15b_unwrap_none_trap",
        trap_src,
        CompileOptions::default(),
    );
    assert_eq!(trap_out.status.code(), Some(AbiStatus::UnwrapNone as i32));
}

#[test]
fn at_15c_rejects_non_exhaustive_match_and_warns_unreachable_arms() {
    // 1. Missing enum variant -> E0310 naming the missing variant
    let miss_enum = r#"
enum Color { Red, Green, Blue }
fn code(c: Color) -> Int64 {
    return match c {
        Color::Red => 1,
        Color::Green => 2,
    }
}
fn main() -> Unit {}
"#;
    let r1 = check_source("miss_enum.velo", miss_enum, CompileOptions::default());
    assert!(
        r1.diagnostics
            .items()
            .iter()
            .any(|d| d.code == "E0310" && d.message.contains("Color::Blue"))
    );

    // 2. Missing None on Option -> E0310
    let miss_opt = r#"
fn unwrap_bad(o: Option<Int64>) -> Int64 {
    return match o { Some(v) => v }
}
fn main() -> Unit {}
"#;
    let r2 = check_source("miss_opt.velo", miss_opt, CompileOptions::default());
    assert!(r2.diagnostics.items().iter().any(|d| d.code == "E0310"));

    // 3. Missing Err on Result -> E0310
    let miss_res = r#"
fn ok_only(r: Result<Int64, Error>) -> Int64 {
    return match r { Ok(v) => v }
}
fn main() -> Unit {}
"#;
    let r3 = check_source("miss_res.velo", miss_res, CompileOptions::default());
    assert!(r3.diagnostics.items().iter().any(|d| d.code == "E0310"));

    // 4. Missing false on Bool -> E0310
    let miss_bool = "fn f(b: Bool) -> Int64 { return match b { true => 1 } }\nfn main() -> Unit {}\n";
    let r4 = check_source("miss_bool.velo", miss_bool, CompileOptions::default());
    assert!(r4.diagnostics.items().iter().any(|d| d.code == "E0310"));

    // 5. Open domain Int64 without wildcard -> E0310
    let miss_int = "fn f(n: Int64) -> Int64 { return match n { 0 => 1, 1 => 2 } }\nfn main() -> Unit {}\n";
    let r5 = check_source("miss_int.velo", miss_int, CompileOptions::default());
    assert!(r5.diagnostics.items().iter().any(|d| d.code == "E0310"));

    // 6. Unreachable arm after `_` -> W0102 (warning by default, error with deny_warnings)
    let unreach = r#"
enum Bit { Zero, One }
fn f(b: Bit) -> Int64 {
    return match b {
        _ => 0,
        Bit::One => 1,
    }
}
fn main() -> Unit {}
"#;
    let r6 = check_source("unreach.velo", unreach, CompileOptions::default());
    assert!(r6.succeeded());
    assert!(r6.diagnostics.items().iter().any(|d| d.code == "W0102"));

    let r6_deny = check_source(
        "unreach_deny.velo",
        unreach,
        CompileOptions {
            policy: DiagnosticPolicy {
                deny_unused_result: false,
                deny_warnings: true,
            },
            ..CompileOptions::default()
        },
    );
    assert!(!r6_deny.succeeded());
}

#[test]
fn at_15d_enforces_ownership_recursion_and_ref_payload_rules_on_enums() {
    // 1. Non-Copy enum containing String moved by `match s` -> E0402 on subsequent use
    let move_enum = r#"
enum Msg { Empty, Text(String) }
fn main() -> Unit effects [io.stdout] {
    let m = Msg::Text("secret")
    let n = match m {
        Msg::Empty => 0,
        Msg::Text(_) => 1,
    }
    print(n)
    let k = match m {
        Msg::Empty => 0,
        Msg::Text(_) => 2,
    }
    print(k)
}
"#;
    let r1 = check_source("move_enum.velo", move_enum, CompileOptions::default());
    assert!(r1.diagnostics.items().iter().any(|d| d.code == "E0402"));

    // 2. Borrowing via `match &m` allows reusing `m` safely!
    let borrow_enum = r#"
enum Msg { Empty, Text(String) }
fn main() -> Unit effects [io.stdout] {
    let m = Msg::Text("shared")
    let n = match &m {
        Msg::Empty => 0,
        Msg::Text(_) => 1,
    }
    let k = match &m {
        Msg::Empty => 0,
        Msg::Text(s) => {
            print(s)
            2
        },
    }
    assert(n + k == 3)
}
"#;
    let r2 = check_source("borrow_enum.velo", borrow_enum, CompileOptions::default());
    assert!(r2.succeeded(), "unexpected: {:?}", r2.diagnostics.items());

    // 3. Direct and mutual recursive enum -> E0311
    let rec_enum = "enum List { Nil, Cons(Int64, List) }\nfn main() -> Unit {}\n";
    let r3 = check_source("rec_enum.velo", rec_enum, CompileOptions::default());
    assert!(r3.diagnostics.items().iter().any(|d| d.code == "E0311"));

    let mutual_rec = "struct Wrap { e: Loop }\nenum Loop { Next(Wrap) }\nfn main() -> Unit {}\n";
    let r4 = check_source("mutual_rec.velo", mutual_rec, CompileOptions::default());
    assert!(r4.diagnostics.items().iter().any(|d| d.code == "E0311"));

    // 4. Reference in enum variant payload -> E0312
    let ref_enum = "enum Bad { Borrowed(&Int64) }\nfn main() -> Unit {}\n";
    let r5 = check_source("ref_enum.velo", ref_enum, CompileOptions::default());
    assert!(r5.diagnostics.items().iter().any(|d| d.code == "E0312"));
}
