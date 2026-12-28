//! Acceptance Tests AT-17 (VELO-SPEC-013, M10):
//! Safe Collections (`Vec<T>`), Bounds-Checked Indexing (`AbiStatus::IndexOutOfBounds = 9`),
//! `for` Loops (`start..end` and collections), Dynamic `String`, `Percentage`,
//! `DynamicMoney` (`AbiStatus::CurrencyMismatch = 6`), Ownership / Iterator Invalidation,
//! and Bit-for-Bit WASM/WASI vs LLVM Native Parity.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;
use velo_rt_abi::AbiStatus;

#[test]
fn at_17a_vec_for_ranges_and_aggregate_elements_parity_wasm_and_llvm() {
    let src = r#"
struct Entry {
    id: Int64,
    amount: Decimal,
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. Int64 vector literal + mutation + pop + safe get
    let mut nums = [10, 20, 30]
    assert(nums.len() == 3)
    assert(!nums.is_empty())
    nums[1] = 25
    nums.push(40)
    assert(nums.len() == 4)
    assert(nums[0] == 10)
    assert(nums[1] == 25)
    assert(nums[3] == 40)

    let popped = nums.pop()
    assert(popped.unwrap() == 40)
    assert(nums.len() == 3)
    assert(nums.get(2).unwrap() == 30)
    assert(nums.get(3).is_none())
    assert(nums.get(-1).is_none())

    // 2. Geometric growth (> initial capacity 4) with Struct elements and range `for`
    let mut entries: Vec<Entry> = Vec::<Entry>::new()
    assert(entries.is_empty())
    for i in 1..12 {
        if i == 5 {
            continue
        }
        if i == 10 {
            break
        }
        entries.push(Entry {
            id: i,
            amount: Decimal::from_i64(i) * 1.25,
        })
    }
    // i in {1, 2, 3, 4, 6, 7, 8, 9} => 8 entries, sum(i) = 40, sum(amount) = 50.00
    assert(entries.len() == 8)
    entries[0] = Entry { id: 100, amount: 10.00 }
    assert(entries[0].id == 100)
    assert(entries[0].amount == 10.00)

    // Pop an aggregate struct element (i=9, amount=11.25)
    let last_entry = entries.pop().unwrap()
    assert(last_entry.id == 9)
    assert(last_entry.amount == 11.25)

    // Iterate over remaining 7 entries by reference
    let mut sum_amount = 0.00
    for e in &entries {
        sum_amount = sum_amount + e.amount
    }
    // Original 50.00 - 1.25 + 10.00 - 11.25 = 47.50
    assert(sum_amount == 47.50)

    // Pop until empty returns None
    let mut empty_v: Vec<Int64> = []
    assert(empty_v.pop().is_none())
    empty_v.push(7)
    assert(empty_v.pop().unwrap() == 7)
    assert(empty_v.pop().is_none())

    print(entries.len())
    print(sum_amount)
    print(last_entry.amount)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at17a_vec_for_aggregates",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "7\n47.50\n11.25\n"
        );
    }
}

#[test]
fn at_17b_dynamic_string_percentage_and_dynamic_money_parity() {
    let src = r#"
fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. Dynamic String concatenation, len, is_empty, contains
    let a = "VELO"
    let b = "-0.2"
    let joined = a + b + "-FINANCE"
    assert(joined == "VELO-0.2-FINANCE")
    assert(joined.len() == 16)
    assert(!joined.is_empty())
    assert(joined.contains("0.2"))
    assert(joined.contains("VELO"))
    assert(joined.contains("FINANCE"))
    assert(!joined.contains("COBOL"))
    assert("".is_empty())
    assert("".len() == 0)
    // Operands of `+` are borrowed, not moved!
    assert(a == "VELO")
    assert(b == "-0.2")

    // 2. Exact Percentage
    let disc = Percentage::new(12.5)
    assert(disc.value() == 12.5)
    assert(disc.as_ratio() == 0.125)
    let saved = disc.of(200.00, 2, RoundingMode::HALF_UP).unwrap()
    assert(saved == 25.00)

    let tax = Percentage::new(18.0)
    let igv = tax.of(100.01, 2, RoundingMode::HALF_EVEN).unwrap()
    // 100.01 * 0.18 = 18.0018 -> 18.00
    assert(igv == 18.00)

    // 3. DynamicMoney same-currency add/sub and cross-currency rejection
    let m1 = DynamicMoney::new("PEN", 150.40)
    let m2 = DynamicMoney::new("PEN", 49.60)
    let sum = m1.add(m2).unwrap()
    assert(sum.currency() == "PEN")
    assert(sum.amount() == 200.00)

    let refund = DynamicMoney::new("PEN", 25.75)
    let net = sum.sub(refund).unwrap()
    assert(net.currency() == "PEN")
    assert(net.amount() == 174.25)

    // Currency mismatch produces Err (runtime guard without trap)
    let usd = DynamicMoney::new("USD", 10.00)
    let bad_add = net.add(usd)
    assert(bad_add.is_err())
    let eur = DynamicMoney::new("EUR", 5.00)
    let bad_sub = net.sub(eur)
    assert(bad_sub.is_err())

    // 4. Vec<String> and Vec<DynamicMoney> parity across WASM and LLVM
    let mut tags = ["ALPHA", "BETA"]
    tags.push("GAMMA")
    assert(tags.len() == 3)
    assert(tags[2] == "GAMMA")
    let mut joined_tags = ""
    for t in &tags {
        joined_tags = joined_tags + t + ","
    }
    assert(joined_tags == "ALPHA,BETA,GAMMA,")

    let mut wallet: Vec<DynamicMoney> = Vec::<DynamicMoney>::new()
    wallet.push(DynamicMoney::new("USD", 10.50))
    wallet.push(DynamicMoney::new("USD", 20.25))
    let w_pop = wallet.pop().unwrap()
    assert(w_pop.currency() == "USD")
    assert(w_pop.amount() == 20.25)
    assert(wallet.len() == 1)

    print(joined)
    print(saved)
    print(igv)
    print(net.currency())
    print(net.amount())
    print(joined_tags)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at17b_string_pct_dynmoney",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "VELO-0.2-FINANCE\n25.00\n18.00\nPEN\n174.25\nALPHA,BETA,GAMMA,\n"
        );
    }
}

#[test]
fn at_17c_oob_index_traps_with_index_out_of_bounds_in_both_backends() {
    let oob_high = r#"
fn main() -> Unit {
    let xs = [1, 2, 3]
    let _boom = xs[99]
}
"#;
    let out_high = assert_wasm_and_native_parity(
        "at17c_oob_high",
        oob_high,
        CompileOptions::default(),
    );
    assert_eq!(
        out_high.status.code(),
        Some(AbiStatus::IndexOutOfBounds as i32)
    );

    let oob_neg = r#"
fn main() -> Unit {
    let xs = [10, 20]
    let _boom = xs[-1]
}
"#;
    let out_neg = assert_wasm_and_native_parity(
        "at17c_oob_neg",
        oob_neg,
        CompileOptions::default(),
    );
    assert_eq!(
        out_neg.status.code(),
        Some(AbiStatus::IndexOutOfBounds as i32)
    );

    let oob_write = r#"
fn main() -> Unit {
    let mut xs = [1, 2]
    xs[2] = 99
}
"#;
    let out_write = assert_wasm_and_native_parity(
        "at17c_oob_write",
        oob_write,
        CompileOptions::default(),
    );
    assert_eq!(
        out_write.status.code(),
        Some(AbiStatus::IndexOutOfBounds as i32)
    );
}

#[test]
fn at_17d_enforces_mutability_ownership_and_iterator_invalidation_on_vec() {
    // 1. Immutable Vec cannot `.push(...)` -> E0401
    let immut_push = r#"
fn main() -> Unit {
    let xs = [1, 2, 3]
    xs.push(4)
}
"#;
    let r1 = check_source("immut_push.velo", immut_push, CompileOptions::default());
    assert!(
        r1.diagnostics.items().iter().any(|d| d.code == "E0401"),
        "expected E0401, got: {:?}",
        r1.diagnostics.items()
    );

    // 2. Immutable Vec cannot assign `xs[0] = 9` -> E0401
    let immut_assign = r#"
fn main() -> Unit {
    let xs = [1, 2, 3]
    xs[0] = 9
}
"#;
    let r2 = check_source("immut_assign.velo", immut_assign, CompileOptions::default());
    assert!(
        r2.diagnostics.items().iter().any(|d| d.code == "E0401"),
        "expected E0401, got: {:?}",
        r2.diagnostics.items()
    );

    // 3. Use-after-move of Vec -> E0402
    let move_vec = r#"
fn consume(v: Vec<Int64>) -> Int64 {
    return v.len()
}
fn main() -> Unit {
    let xs = [1, 2, 3]
    let n = consume(xs)
    assert(n == 3)
    let _again = xs.len()
}
"#;
    let r3 = check_source("move_vec.velo", move_vec, CompileOptions::default());
    assert!(
        r3.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402, got: {:?}",
        r3.diagnostics.items()
    );

    // 4. Iterator invalidation: mutating `xs` inside `for x in xs` -> E0403
    let iter_inval = r#"
fn main() -> Unit {
    let mut xs = [1, 2, 3]
    for x in xs {
        xs.push(x)
    }
}
"#;
    let r4 = check_source("iter_inval.velo", iter_inval, CompileOptions::default());
    assert!(
        r4.diagnostics.items().iter().any(|d| d.code == "E0403"),
        "expected E0403 for iterator invalidation, got: {:?}",
        r4.diagnostics.items()
    );

    // 5. DynamicMoney mismatch unwrap traps deterministically with CurrencyMismatch (6) in BOTH backends!
    let mismatch_trap = r#"
fn main() -> Unit {
    let a = DynamicMoney::new("USD", 10.00)
    let b = DynamicMoney::new("EUR", 5.00)
    let _boom = a.add(b).unwrap()
}
"#;
    let out_mismatch = assert_wasm_and_native_parity(
        "at17d_currency_mismatch_trap",
        mismatch_trap,
        CompileOptions::default(),
    );
    assert_eq!(
        out_mismatch.status.code(),
        Some(AbiStatus::CurrencyMismatch as i32)
    );
}
