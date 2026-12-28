//! Acceptance Tests AT-21 (VELO-SPEC-017, M14):
//! Deterministic Insertion-Ordered `HashMap<K, V>` (`String`, `Int64`, `Bool`, canonical `Decimal`),
//! `String` Primitives (`trim`, `starts_with`, `ends_with`, `to_upper`, `to_lower`, `split`),
//! Safe Explicit Parsing (`Decimal::parse`, `Int64::parse`), Pure-VELO `std::text`,
//! Ownership/Key Safety (`E0313`, `E0401`–`E0403`, `W0101`), and Bit-for-Bit WASM vs LLVM Parity.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;

#[test]
fn at_21a_deterministic_hashmap_all_key_types_rehash_and_aggregates_parity() {
    let src = r#"
struct Account {
    code: String,
    balance: Decimal,
}

fn add_entry(m: &mut HashMap<Int64, Account>, id: Int64, code: String, bal: Decimal) -> Unit {
    m.insert(id, Account { code: code, balance: bal })
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. HashMap<String, Decimal> with updates, removals, tombstones, and multiple rehashes (>20 keys)
    let mut ledger = HashMap::<String, Decimal>::new()
    assert(ledger.is_empty())
    assert(ledger.len() == 0)

    ledger.insert("ALPHA", 10.00)
    ledger.insert("BETA", 20.00)
    ledger.insert("GAMMA", 30.00)
    // In-place update preserves insertion position
    ledger.insert("BETA", 25.50)
    assert(ledger.len() == 3)
    assert(ledger.get("BETA").unwrap() == 25.50)

    // Remove middle entry and verify remaining insertion order
    let old = ledger.remove("BETA")
    assert(old.unwrap() == 25.50)
    assert(!ledger.contains_key("BETA"))
    assert(ledger.remove("BETA").is_none())
    assert(ledger.len() == 2)

    let ks = ledger.keys()
    assert(ks.len() == 2)
    assert(ks[0] == "ALPHA")
    assert(ks[1] == "GAMMA")
    let vs = ledger.values()
    assert(vs[0] == 10.00)
    assert(vs[1] == 30.00)

    // 2. HashMap<Int64, Account> with 24 entries forcing multiple geometric rehashes
    let mut accounts: HashMap<Int64, Account> = HashMap::new()
    for i in 0..24 {
        add_entry(&mut accounts, i, "ACC", Decimal::from_i64(i) * 1.50)
    }
    assert(accounts.len() == 24)
    // Remove even keys, then insert 10 more to stress tombstones + compaction rehash
    for i in 0..12 {
        let removed = accounts.remove(i * 2)
        assert(removed.is_some())
    }
    assert(accounts.len() == 12)
    for i in 100..110 {
        add_entry(&mut accounts, i, "NEW", Decimal::from_i64(i))
    }
    assert(accounts.len() == 22)
    assert(accounts.get(0).is_none())
    assert(accounts.get(1).unwrap().balance == 1.50)
    assert(accounts.get(23).unwrap().balance == 34.50)
    assert(accounts.get(109).unwrap().balance == 109.0)

    let acc_keys = accounts.keys()
    assert(acc_keys[0] == 1)
    assert(acc_keys[1] == 3)
    assert(acc_keys[12] == 100)
    assert(acc_keys[21] == 109)

    // 3. HashMap<Bool, String>
    let mut flags = HashMap::<Bool, String>::new()
    flags.insert(true, "ENABLED")
    flags.insert(false, "DISABLED")
    assert(flags.get(true).unwrap() == "ENABLED")
    assert(flags.get(false).unwrap() == "DISABLED")

    // 4. HashMap<Decimal, Int64> with canonical numeric equivalence (1.0 == 1.00 == 1, -0.00 == 0.0)
    let mut rates = HashMap::<Decimal, Int64>::new()
    rates.insert(1.0, 100)
    rates.insert(0.25, 25)
    rates.insert(0.0, 0)
    assert(rates.get(1.00).unwrap() == 100)
    assert(rates.get(1.000).unwrap() == 100)
    assert(rates.get(0.2500).unwrap() == 25)
    assert(rates.get(-0.00).unwrap() == 0)
    // Overwrite via differently-scaled equivalent decimal
    rates.insert(1.00, 101)
    assert(rates.len() == 3)
    assert(rates.get(1.0).unwrap() == 101)

    print(accounts.len())
    print(accounts.get(23).unwrap().balance)
    print(rates.get(1.000).unwrap())
    print(flags.get(true).unwrap())
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at21a_hashmap_parity",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "22\n34.50\n101\nENABLED\n"
        );
    }
}

#[test]
fn at_21b_string_primitives_safe_parsing_and_std_text_parity() {
    let src = r#"
import std::text { parse_decimal, parse_i64, is_blank, normalize_code, join, split_csv_line, parse_decimal_csv }

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. String primitives (`trim`, `starts_with`, `ends_with`, `to_upper`, `to_lower`, `split`)
    let raw = "  \t Velo-Finance_2026 \r\n "
    let trimmed = raw.trim()
    assert(trimmed == "Velo-Finance_2026")
    assert(trimmed.starts_with("Velo-"))
    assert(!trimmed.starts_with("velo-"))
    assert(trimmed.ends_with("_2026"))
    assert(!trimmed.ends_with("2025"))
    assert(trimmed.to_upper() == "VELO-FINANCE_2026")
    assert(trimmed.to_lower() == "velo-finance_2026")
    // Verify original `raw` was NOT moved by `.trim()`
    assert(raw.len() > trimmed.len())

    let parts = "a,,b,c".split(",")
    assert(parts.len() == 4)
    assert(parts[0] == "a")
    assert(parts[1] == "")
    assert(parts[2] == "b")
    assert(parts[3] == "c")

    let no_split = "abc".split("")
    assert(no_split.len() == 1)
    assert(no_split[0] == "abc")

    // 2. Strict Decimal::parse & Int64::parse (edge cases + exact scale + i64::MIN/MAX)
    let d1 = Decimal::parse("0.10")?
    let d2 = Decimal::parse("0.20")?
    assert(d1 + d2 == 0.30)
    let d_huge = Decimal::parse("-12345678901234567890.123456")?
    assert(d_huge + 0.123456 == -12345678901234567890.000000)
    assert(Decimal::parse("-0.00")? == 0.0)

    // Strict rejections (no implicit trim, no dangling dot, no overflow)
    assert(Decimal::parse(" 1.5 ").is_err())
    assert(Decimal::parse(".5").is_err())
    assert(Decimal::parse("5.").is_err())
    assert(Decimal::parse("1.2.3").is_err())
    assert(Decimal::parse("").is_err())
    assert(Decimal::parse("abc").is_err())
    assert(Decimal::parse("100000000000000000000000000000000000000").is_err())

    let min_i = Int64::parse("-9223372036854775808")?
    let max_i = Int64::parse("9223372036854775807")?
    assert(max_i == 9223372036854775807)
    assert(min_i + max_i == -1)
    assert(Int64::parse("+12345")? == 12345)
    assert(Int64::parse("9223372036854775808").is_err())
    assert(Int64::parse("-9223372036854775809").is_err())
    assert(Int64::parse("12x").is_err())
    assert(Int64::parse("").is_err())

    // 3. `std::text` pure-VELO standard library module
    assert(is_blank("  \t\r\n "))
    assert(!is_blank("x"))
    assert(normalize_code("  pen\n") == "PEN")
    assert(parse_decimal("  42.50  ")? == 42.50)
    assert(parse_i64("\t -77 \n")? == -77)

    let csv_cols = split_csv_line(" usd , eur , pen ")
    let joined = join(csv_cols.as_slice(), "-")
    assert(joined == "usd-eur-pen")

    let nums = parse_decimal_csv(" 1.25 , 2.75 , 6.00 ")?
    assert(nums.len() == 3)
    assert(nums.fold(0.00, |a, b| a + b) == 10.00)
    assert(parse_decimal_csv("   ")?.is_empty())
    assert(parse_decimal_csv("1.00, BAD, 2.00").is_err())

    print(d1 + d2)
    print(d_huge)
    print(min_i)
    print(joined)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at21b_string_parse_std_text",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "0.30\n-12345678901234567890.123456\n-9223372036854775808\nusd-eur-pen\n"
        );
    }
}

#[test]
fn at_21c_parse_err_unwrap_produces_identical_abi_status_in_wasm_and_native() {
    let cases = [
        (
            "dec_invalid_format",
            r#"
fn main() -> Result<Unit, Error> {
    let _x = Decimal::parse("not_a_decimal")?
    return Ok(())
}
"#,
            5, // AbiStatus::InvalidFormat
        ),
        (
            "dec_overflow",
            r#"
fn main() -> Result<Unit, Error> {
    let _x = Decimal::parse("100000000000000000000000000000000000000")?
    return Ok(())
}
"#,
            1, // AbiStatus::Overflow
        ),
        (
            "i64_invalid_format",
            r#"
fn main() -> Result<Unit, Error> {
    let _x = Int64::parse("12abc")?
    return Ok(())
}
"#,
            5, // AbiStatus::InvalidFormat
        ),
        (
            "i64_overflow",
            r#"
fn main() -> Result<Unit, Error> {
    let _x = Int64::parse("9223372036854775808")?
    return Ok(())
}
"#,
            1, // AbiStatus::Overflow
        ),
    ];

    for (name, src, expected_code) in cases {
        let out = assert_wasm_and_native_parity(
            &format!("at21c_{name}"),
            src,
            CompileOptions {
                opt_level: OptLevel::O0,
                ..CompileOptions::default()
            },
        );
        assert_eq!(
            out.status.code(),
            Some(expected_code),
            "case `{name}` must exit with AbiStatus {expected_code}"
        );
    }
}

#[test]
fn at_21d_enforces_hashmap_key_types_immutability_move_borrowing_and_unused_parse_result() {
    // 1. Float64 & Vec<T> rejected as HashMap keys -> E0313
    let bad_float_key = r#"
fn main() -> Unit {
    let _m = HashMap::<Float64, Int64>::new()
}
"#;
    let r1 = check_source("bad_float_key.velo", bad_float_key, CompileOptions::default());
    assert!(
        r1.diagnostics.items().iter().any(|d| d.code == "E0313"),
        "expected E0313 for Float64 HashMap key, got: {:?}",
        r1.diagnostics.items()
    );

    let bad_vec_key = r#"
fn main() -> Unit {
    let _m: HashMap<Vec<Int64>, Int64> = HashMap::new()
}
"#;
    let r1b = check_source("bad_vec_key.velo", bad_vec_key, CompileOptions::default());
    assert!(
        r1b.diagnostics.items().iter().any(|d| d.code == "E0313"),
        "expected E0313 for Vec HashMap key, got: {:?}",
        r1b.diagnostics.items()
    );

    // 2. Mutating an immutable HashMap -> E0401
    let immut_insert = r#"
fn main() -> Unit {
    let m = HashMap::<String, Int64>::new()
    m.insert("k", 1)
}
"#;
    let r2 = check_source("immut_insert.velo", immut_insert, CompileOptions::default());
    assert!(
        r2.diagnostics.items().iter().any(|d| d.code == "E0401"),
        "expected E0401 for insert on immutable HashMap, got: {:?}",
        r2.diagnostics.items()
    );

    // 3. Using HashMap after move -> E0402
    let use_after_move = r#"
fn consume(m: HashMap<String, Int64>) -> Int64 { return m.len() }
fn main() -> Unit {
    let m = HashMap::<String, Int64>::new()
    let _n = consume(m)
    let _n2 = m.len()
}
"#;
    let r3 = check_source("map_move.velo", use_after_move, CompileOptions::default());
    assert!(
        r3.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 for using moved HashMap, got: {:?}",
        r3.diagnostics.items()
    );

    // 4. Mutating HashMap while shared borrow is active -> E0403
    let borrow_conflict = r#"
fn main() -> Unit {
    let mut m = HashMap::<String, Int64>::new()
    let r = &m
    m.insert("x", 1)
    assert(r.len() >= 0)
}
"#;
    let r4 = check_source("map_borrow.velo", borrow_conflict, CompileOptions::default());
    assert!(
        r4.diagnostics.items().iter().any(|d| d.code == "E0403"),
        "expected E0403 for mutating borrowed HashMap, got: {:?}",
        r4.diagnostics.items()
    );

    // 5. Lookups & parse borrow their String keys/inputs cleanly without moving
    let borrow_ok = r#"
fn main() -> Unit {
    let mut m = HashMap::<String, Int64>::new()
    m.insert("USD", 10)
    let key = "USD"
    assert(m.contains_key(key))
    assert(m.get(key).unwrap() == 10)
    let raw = "42"
    let n = Int64::parse(raw).unwrap()
    assert(n == 42 && raw == "42" && key == "USD")
}
"#;
    let r5 = check_source("lookup_borrow_ok.velo", borrow_ok, CompileOptions::default());
    assert!(
        !r5.diagnostics.has_errors(),
        "expected lookups and parse to borrow String cleanly, got: {:?}",
        r5.diagnostics.items()
    );

    // 6. Discarding `Decimal::parse(...)` Result triggers W0101
    let unused_parse = r#"
fn main() -> Unit {
    Decimal::parse("12.34")
}
"#;
    let r6 = check_source("unused_parse.velo", unused_parse, CompileOptions::default());
    assert!(
        r6.diagnostics.items().iter().any(|d| d.code == "W0101"),
        "expected W0101 for unused Decimal::parse Result, got: {:?}",
        r6.diagnostics.items()
    );
}
