//! Acceptance Tests AT-20 (VELO-SPEC-016, M13):
//! First-Class Functions (`fn(P...) -> R`), By-Value Capturing Closures (`|x| ...`, `|| ...`),
//! Functional Combinators (`.map()`, `.filter()`, `.fold()`), Bounds-Checked Immutable Slices
//! (`&[T]`, `v[a..b]`, `s[a..b]`, `v.as_slice()`), NLL Borrow Safety (`E0403`/`E0404`),
//! Capture Ownership (`E0402`/`E0312`), Closure Purity (`E0501`), and Bit-for-Bit WASM vs LLVM Parity.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;
use velo_rt_abi::AbiStatus;

#[test]
fn at_20a_fn_values_capturing_closures_and_returning_closures_parity() {
    let src = r#"
struct PricingRule {
    fee: Decimal,
    scale: Decimal,
}

fn double_int(x: Int64) -> Int64 {
    return x * 2
}

fn apply_i64(f: fn(Int64) -> Int64, x: Int64) -> Int64 {
    return f(x)
}

fn make_markup(rate: Decimal) -> fn(Decimal) -> Decimal {
    return |price: Decimal| -> Decimal {
        return price * (1.00 + rate)
    }
}

fn make_tagger(prefix: String) -> fn(String) -> String {
    return |body: String| -> String {
        return prefix + ":" + body
    }
}

fn make_nested_adder(a: Int64) -> fn(Int64) -> fn(Int64) -> Int64 {
    return |b: Int64| -> fn(Int64) -> Int64 {
        return |c: Int64| -> Int64 {
            return a + b + c
        }
    }
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. Named function passed as first-class `fn` value and stored in variable
    let f_named: fn(Int64) -> Int64 = double_int
    assert(f_named(21) == 42)
    assert(apply_i64(double_int, 15) == 30)

    // 2. Zero-parameter closure (`|| ...`) and non-capturing expression closure
    let answer = || 42
    assert(answer() == 42)
    assert(apply_i64(|n| n + 7, 10) == 17)

    // 3. Returning capturing closures over Decimal and String (called multiple times!)
    let with_tax = make_markup(0.18)
    let p1 = with_tax(100.00)
    let p2 = with_tax(50.00)
    assert(p1 == 118.0000)
    assert(p2 == 59.0000)

    let tagger = make_tagger("INV")
    let t1 = tagger("001")
    let t2 = tagger("002")
    assert(t1 == "INV:001")
    assert(t2 == "INV:002")

    // 4. Capturing an aggregate struct + block closure with local `let` & `return`
    let rule = PricingRule { fee: 2.50, scale: 1.10 }
    let compute = |base: Decimal| -> Decimal {
        let scaled = base * rule.scale
        return scaled + rule.fee
    }
    assert(compute(10.00) == 13.5000)
    assert(compute(20.00) == 24.5000)

    // 5. Nested closures capturing across 2 levels
    let add_10 = make_nested_adder(10)
    let add_10_20 = add_10(20)
    let sum3 = add_10_20(12)
    assert(sum3 == 42)

    print(p1)
    print(t1)
    print(compute(10.00))
    print(sum3)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at20a_fn_and_closures",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "118.0000\nINV:001\n13.5000\n42\n"
        );
    }
}

#[test]
fn at_20b_combinators_map_filter_fold_and_safe_slices_parity() {
    let src = r#"
struct Entry {
    label: String,
    amount: Decimal,
}

fn triple_dec(x: Decimal) -> Decimal {
    return x * 3.00
}

fn is_positive(x: Decimal) -> Bool {
    return x > 0.00
}

fn inspect_slice(s: &[Decimal]) -> Decimal {
    let mut acc = 0.00
    for item in s {
        acc = acc + item
    }
    return acc
}

fn transform_slice<T, U>(s: &[T], f: fn(T) -> U) -> Vec<U> {
    return s.map(f)
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. Safe slicing on Vec<Decimal>: full `as_slice`, sub-slice, empty slice, `.get()`, `for`
    let amounts = [0.10, 0.20, 0.30, 0.40, 0.50]
    let full = amounts.as_slice()
    assert(full.len() == 5)
    assert(!full.is_empty())

    let mid = amounts[1..4]
    assert(mid.len() == 3)
    assert(mid[0] == 0.20)
    assert(mid[2] == 0.40)

    let sub = mid[0..2]
    assert(sub.len() == 2)
    assert(inspect_slice(sub) == 0.50)

    let empty = amounts[2..2]
    assert(empty.len() == 0)
    assert(empty.is_empty())
    assert(empty.get(0).is_none())
    assert(sub.get(1).unwrap() == 0.30)

    // 2. Combinators on slices with named functions, generic higher-order fns, AND capturing closures
    let bonus = 1.00
    let slice_mapped = transform_slice::<Decimal, Decimal>(sub, triple_dec).map(|x| x + bonus)
    let slice_sum = slice_mapped.fold(0.00, |acc, v| acc + v)
    assert(slice_sum == 3.5000)

    let mixed = [-5.00, 0.10, -1.00, 0.20]
    let pos_sum = mixed.as_slice().filter(is_positive).fold(0.00, |a, b| a + b)
    assert(pos_sum == 0.30)

    // 3. Combinators on Vec<Struct> and Move-type Vec<String>
    let entries = [
        Entry { label: "A", amount: 10.50 },
        Entry { label: "B", amount: 25.00 },
        Entry { label: "C", amount: 5.25 },
    ]
    let threshold = 10.00
    let big_total = entries
        .filter(|e| e.amount >= threshold)
        .map(|e| e.amount)
        .fold(0.00, |acc, x| acc + x)
    assert(big_total == 35.50)

    let tags = ["alpha", "beta", "alpine"]
    let kept = tags.filter(|t| t.contains("al"))
    assert(kept.len() == 2)
    assert(kept[0] == "alpha")
    assert(kept[1] == "alpine")

    print(slice_sum)
    print(pos_sum)
    print(big_total)
    print(kept.len())
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at20b_combinators_and_slices",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "3.5000\n0.30\n35.50\n2\n"
        );
    }
}

#[test]
fn at_20c_slice_oob_and_invalid_ranges_trap_index_out_of_bounds_in_both_backends() {
    let cases = [
        (
            "neg_start",
            r#"
fn main() -> Unit {
    let v = [1, 2, 3]
    let _s = v[-1..2]
}
"#,
        ),
        (
            "inverted_range",
            r#"
fn main() -> Unit {
    let v = [1, 2, 3, 4]
    let _s = v[3..1]
}
"#,
        ),
        (
            "end_past_len",
            r#"
fn main() -> Unit {
    let v = [1, 2, 3]
    let _s = v[0..99]
}
"#,
        ),
        (
            "slice_index_oob",
            r#"
fn main() -> Unit {
    let v = [10, 20, 30]
    let s = v[0..2]
    let _x = s[99]
}
"#,
        ),
        (
            "subslice_oob",
            r#"
fn main() -> Unit {
    let v = [10, 20, 30]
    let s = v[0..2]
    let _sub = s[1..5]
}
"#,
        ),
    ];

    for (name, src) in cases {
        let out = assert_wasm_and_native_parity(
            &format!("at20c_{name}"),
            src,
            CompileOptions {
                opt_level: OptLevel::O0,
                ..CompileOptions::default()
            },
        );
        assert_eq!(
            out.status.code(),
            Some(AbiStatus::IndexOutOfBounds as i32),
            "case `{name}` must trap with AbiStatus::IndexOutOfBounds (9)"
        );
    }
}

#[test]
fn at_20d_enforces_slice_borrowing_closure_capture_ownership_and_purity() {
    // 1. Mutating Vec while derived slice is still live -> E0403
    let slice_borrow_conflict = r#"
fn main() -> Unit {
    let mut v = [1, 2, 3]
    let s = v[0..2]
    v.push(4)
    assert(s[0] == 1)
}
"#;
    let r1 = check_source("slice_conflict.velo", slice_borrow_conflict, CompileOptions::default());
    assert!(
        r1.diagnostics.items().iter().any(|d| d.code == "E0403"),
        "expected E0403 when mutating Vec while slice is live, got: {:?}",
        r1.diagnostics.items()
    );

    // 1b. Mutating Vec AFTER last use of derived slice (NLL) -> compiles cleanly!
    let slice_nll_ok = r#"
fn main() -> Unit {
    let mut v = [1, 2, 3]
    let s = v[0..2]
    let first = s[0]
    assert(first == 1)
    v.push(4)
    assert(v.len() == 4)
}
"#;
    let r1b = check_source("slice_nll_ok.velo", slice_nll_ok, CompileOptions::default());
    assert!(
        !r1b.diagnostics.has_errors(),
        "expected NLL to allow Vec mutation after last slice use, got: {:?}",
        r1b.diagnostics.items()
    );

    // 2. Returning a slice borrowing a local Vec -> E0404
    let dangling_slice = r#"
fn leak_slice() -> &[Int64] {
    let v = [10, 20, 30]
    return v[0..2]
}
fn main() -> Unit {
    let _s = leak_slice()
}
"#;
    let r2 = check_source("dangling_slice.velo", dangling_slice, CompileOptions::default());
    assert!(
        r2.diagnostics.items().iter().any(|d| d.code == "E0404"),
        "expected E0404 for returning slice of local Vec, got: {:?}",
        r2.diagnostics.items()
    );

    // 3. Capturing a Move value (`String`) in a closure moves it -> reusing afterward triggers E0402
    let use_after_capture_move = r#"
fn main() -> Unit {
    let label = "SECRET"
    let f = |s: String| -> String { return label + s }
    let _a = f("-1")
    let _b = label
}
"#;
    let r3 = check_source(
        "use_after_capture_move.velo",
        use_after_capture_move,
        CompileOptions::default(),
    );
    assert!(
        r3.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 for using moved value after closure capture, got: {:?}",
        r3.diagnostics.items()
    );

    // 4. Capturing a reference or slice inside a closure -> E0312
    let capture_ref = r#"
fn bad(x: &Int64) -> fn() -> Int64 {
    return || *x
}
fn main() -> Unit {
    let n = 5
    let _f = bad(&n)
}
"#;
    let r4 = check_source("capture_ref.velo", capture_ref, CompileOptions::default());
    assert!(
        r4.diagnostics.items().iter().any(|d| d.code == "E0312"),
        "expected E0312 when closure captures a reference, got: {:?}",
        r4.diagnostics.items()
    );

    let capture_slice = r#"
fn bad_slice(s: &[Int64]) -> fn() -> Int64 {
    return || s.len()
}
fn main() -> Unit {
    let v = [1, 2]
    let _f = bad_slice(v.as_slice())
}
"#;
    let r4b = check_source("capture_slice.velo", capture_slice, CompileOptions::default());
    assert!(
        r4b.diagnostics.items().iter().any(|d| d.code == "E0312"),
        "expected E0312 when closure captures a slice, got: {:?}",
        r4b.diagnostics.items()
    );

    // 5. Effectful operation (`print`) inside a pure closure -> E0501
    let effectful_closure = r#"
fn main() -> Unit effects [io.stdout] {
    let f = |x: Int64| -> Int64 {
        print(x)
        return x
    }
    let _v = f(1)
}
"#;
    let r5 = check_source("effectful_closure.velo", effectful_closure, CompileOptions::default());
    assert!(
        r5.diagnostics.items().iter().any(|d| d.code == "E0501"),
        "expected E0501 for effectful print inside pure closure, got: {:?}",
        r5.diagnostics.items()
    );

    // 6. Passing an effectful named function as a pure `fn(...)` value -> E0501
    let effectful_fn_val = r#"
fn loud(x: Int64) -> Int64 effects [io.stdout] {
    print(x)
    return x
}
fn main() -> Unit effects [io.stdout] {
    let f: fn(Int64) -> Int64 = loud
    let _v = f(5)
}
"#;
    let r6 = check_source("effectful_fn_val.velo", effectful_fn_val, CompileOptions::default());
    assert!(
        r6.diagnostics.items().iter().any(|d| d.code == "E0501"),
        "expected E0501 for converting effectful fn to pure fn value, got: {:?}",
        r6.diagnostics.items()
    );
}
