//! Acceptance tests for WASM call regions (`VELO-SPEC-042`): a call releases what it allocated
//! except its result, and no surviving value is damaged. The native backend does not share this
//! code, so parity checks every result.

use velo_acceptance_tests::{assert_wasm_and_native_parity, compile_and_run};
use velo_driver::CompileOptions;

fn parity(name: &str, source: &str) -> String {
    let out = assert_wasm_and_native_parity(name, source, CompileOptions::default());
    assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// AT-45a: 30M calls taking and returning `Decimal` used to exhaust linear memory and abort.
#[test]
fn at45a_decimal_calls_in_a_long_loop_run_in_constant_memory() {
    let src = r#"fn tax(x: Decimal, r: Decimal) -> Decimal {
    return x * r + 0.5
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut sum = 0.00
    let mut i = 0
    while i < 30000000 {
        sum = sum + tax(12.35, 0.18)
        i = i + 1
    }
    print(sum)
    return Ok(())
}
"#;
    let out = compile_and_run("at45a", src, CompileOptions::default());
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "81690000.0000\n");
}

/// AT-45b: strings, structs, options, results, moved-in values, recursion and collections
/// survive the calls that create or modify them.
#[test]
fn at45b_results_survive_the_release_of_their_call() {
    let src = r##"import std::testing { format_i64 }

struct Line {
    name: String,
    total: Decimal,
    tag: Option<String>,
}

fn add_name(v: &mut Vec<String>, n: Int64) -> Decimal {
    v.push("item" + format_i64(n))
    return 1.5 * 2.0
}

fn retag(l: Line) -> Line {
    let mut m = l
    m.name = m.name + "+"
    m.total = m.total * 1.5
    m.tag = Some(m.name + "#")
    return m
}

fn retag_ok(l: Line) -> Result<Line, Error> {
    return Ok(retag(l))
}

fn part(l: Line) -> Option<String> {
    return l.tag
}

fn fact(n: Int64) -> Decimal {
    if n <= 1 {
        return 1.0
    }
    return fact(n - 1) * 1.1
}

fn deep(n: Int64, s: String) -> String {
    if n == 0 {
        return s
    }
    return deep(n - 1, s + "x")
}

fn count(n: Int64) -> Int64 {
    let mut v = Vec::<String>::new()
    let mut m = HashMap::<String, Decimal>::new()
    let mut i = 0
    while i < n {
        v.push("k" + format_i64(i))
        m.insert("k" + format_i64(i), 1.5)
        i = i + 1
    }
    return v.len() + m.len()
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut names = Vec::<String>::new()
    let mut l = Line { name: "a", total: 1.0, tag: None }
    let mut keep = HashMap::<String, Decimal>::new()
    let mut i = 0
    while i < 5 {
        let d = add_name(&mut names, i)
        l = retag(l)
        l = retag_ok(l)?
        keep.insert(deep(i, "k"), fact(30 + i) + d)
        print(count(20))
        i = i + 1
    }
    for n in names { print(n) }
    for k in keep.keys() { print(k) }
    for v in keep.values() { print(v) }
    print(l.name)
    print(l.total)
    print(part(l).unwrap())
    return Ok(())
}
"##;
    let expected = r##"40
40
40
40
40
item0
item1
item2
item3
item4
k
kx
kxx
kxxx
kxxxx
18.863092971714915744144367048910
20.4494022688864073185588037538010
22.19434249577504805041468412918110
24.113776745352552855456152542099210
26.2251544198878081410017677963091310
a++++++++++
57.66503906250
a++++++++++#
"##;
    assert_eq!(parity("at45b", src), expected);
}

/// AT-45c: a result too large for an unboxed value resumes after the call, which runs once.
#[test]
fn at45c_oversized_result_resumes_after_the_call() {
    let src = r#"fn scaled(x: Decimal, k: Decimal) -> Decimal {
    return x * k
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut sum = 0.0
    let mut x = 1.5
    let mut calls = 0
    while calls < 8 {
        x = scaled(x, 1000.0)
        sum = sum + x
        calls = calls + 1
    }
    print(sum)
    print(calls)
    return Ok(())
}
"#;
    assert_eq!(parity("at45c", src), "1501501501501501501501500.000000000\n8\n");
}
