//! Acceptance Tests AT-14 (VELO-SPEC-010, M7):
//! Nominal Structs, `impl` Methods (`self`, `&self`, `&mut self`), Tuples,
//! Ownership/Borrowing on Composites, and Bit-for-Bit WASM vs LLVM Native Parity.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;

#[test]
fn at_14a_structs_impl_nested_tuples_value_semantics_and_result_parity() {
    let src = r#"
struct Point {
    x: Int64,
    y: Int64,
}

impl Point {
    fn origin() -> Self {
        return Self { x: 0, y: 0 }
    }

    fn sum(&self) -> Int64 {
        return self.x + self.y
    }

    fn shift(&mut self, dx: Int64, dy: Int64) -> Unit {
        self.x = self.x + dx
        self.y = self.y + dy
    }

    fn into_product(self) -> Int64 {
        return self.x * self.y
    }
}

struct Boxed {
    tag: Int64,
    pt: Point,
    balance: Money<USD>,
}

impl Boxed {
    fn create(tag: Int64, x: Int64, y: Int64, usd: Decimal) -> Result<Self, Error> {
        let pt = Point { x, y }
        return Ok(Self {
            tag,
            pt,
            balance: Money::<USD>::new(usd),
        })
    }

    fn add_usd(&mut self, delta: Decimal) -> Unit {
        self.balance = self.balance + Money::<USD>::new(delta)
    }

    fn report(&self) -> Unit effects [io.stdout] {
        print(self.pt.sum())
        print(self.balance)
    }
}

fn build_and_check() -> Result<Boxed, Error> {
    let b = Boxed::create(7, 3, 4, 10.50)?
    return Ok(b)
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. Copy struct value semantics: mutating `a` must NEVER alias copy `b`
    let mut a = Point { x: 10, y: 20 }
    let b = a
    a.x = 99
    assert(a.x == 99)
    assert(b.x == 10)
    a.shift(1, 5)
    assert(a.sum() == 125)
    assert(b.sum() == 30)

    // 2. Temporary rvalue `&self` call and consuming `self` call
    assert(Point::origin().sum() == 0)
    assert(b.into_product() == 200)

    // 3. Nested struct copy isolation, nested field mutation, nested `&mut self`, and `Result<Struct, Error>` with `?`
    let mut box1 = build_and_check()?
    let box2 = box1
    box1.pt.x = 100
    box1.pt.shift(5, 6)
    box1.add_usd(4.25)
    assert(box1.pt.x == 105)
    assert(box1.pt.y == 10)
    assert(box2.pt.x == 3)
    assert(box2.pt.y == 4)
    assert(box2.balance == Money::<USD>::new(10.50))
    box1.report()
    box2.report()

    // 4. Tuples, nested tuple chained `.0.1` indexing, and tuple mutation
    let mut pair: (Int64, Decimal) = (4, 0.1 + 0.2)
    pair.0 = 42
    assert(pair.0 == 42)
    assert(pair.1 == 0.3)

    let nested = ((11, 22), 3.75)
    assert(nested.0.0 == 11)
    assert(nested.0.1 == 22)
    assert(nested.1 == 3.75)
    print(pair.0)
    print(pair.1)
    print(nested.0.1)

    return Ok(())
}
"#;

    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at14a_structs_impl_tuples",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success());
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "115\n14.75\n7\n10.50\n42\n0.3\n22\n"
        );
    }
}

#[test]
fn at_14b_struct_literal_evaluates_fields_strictly_left_to_right() {
    let src = r#"
struct Triple {
    a: Int64,
    b: Int64,
    c: Int64,
}

fn step(n: Int64) -> Int64 effects [io.stdout] {
    print(n)
    return n * 10
}

fn main() -> Unit effects [io.stdout] {
    // Source order is c, a, b -> side effects MUST happen 1, 2, 3 while fields map canonically
    let t = Triple {
        c: step(1),
        a: step(2),
        b: step(3),
    }
    assert(t.c == 10)
    assert(t.a == 20)
    assert(t.b == 30)
    print(t.a)
    print(t.b)
    print(t.c)
}
"#;
    let out = assert_wasm_and_native_parity(
        "at14b_struct_eval_order",
        src,
        CompileOptions::default(),
    );
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "1\n2\n3\n20\n30\n10\n"
    );
}

#[test]
fn at_14c_rejects_struct_field_errors_recursion_and_reference_fields() {
    // Missing field -> E0309
    let missing = "struct P { x: Int64, y: Int64 }\nfn main() -> Unit { let p = P { x: 1 } }\n";
    let r = check_source("missing.velo", missing, CompileOptions::default());
    assert!(r.diagnostics.items().iter().any(|d| d.code == "E0309"));

    // Duplicate field -> E0309
    let dup = "struct P { x: Int64, y: Int64 }\nfn main() -> Unit { let p = P { x: 1, x: 2, y: 3 } }\n";
    let r = check_source("dup.velo", dup, CompileOptions::default());
    assert!(r.diagnostics.items().iter().any(|d| d.code == "E0309"));

    // Unknown field in literal & field access -> E0309
    let unknown = "struct P { x: Int64 }\nfn main() -> Unit { let p = P { x: 1 }; let z = p.nope }\n";
    let r = check_source("unknown.velo", unknown, CompileOptions::default());
    assert!(r.diagnostics.items().iter().any(|d| d.code == "E0309"));

    // Out-of-bounds tuple index -> E0309
    let oob_tuple = "fn main() -> Unit { let t = (1, 2); let bad = t.2 }\n";
    let r = check_source("oob_tuple.velo", oob_tuple, CompileOptions::default());
    assert!(r.diagnostics.items().iter().any(|d| d.code == "E0309"));

    // Recursive infinite-size struct -> E0311
    let rec = "struct Node { next: Node }\nfn main() -> Unit {}\n";
    let r = check_source("rec.velo", rec, CompileOptions::default());
    assert!(r.diagnostics.items().iter().any(|d| d.code == "E0311"));

    // Reference field in struct -> E0312
    let ref_field = "struct Bad { r: &Int64 }\nfn main() -> Unit {}\n";
    let r = check_source("ref_field.velo", ref_field, CompileOptions::default());
    assert!(r.diagnostics.items().iter().any(|d| d.code == "E0312"));
}

#[test]
fn at_14d_enforces_mutability_ownership_borrowing_and_effects_on_structs() {
    // 1. Mutating field on immutable struct -> E0401
    let imm_field = r#"
struct P { x: Int64 }
fn main() -> Unit {
    let p = P { x: 1 }
    p.x = 2
}
"#;
    let r1 = check_source("imm_field.velo", imm_field, CompileOptions::default());
    assert!(r1.diagnostics.items().iter().any(|d| d.code == "E0401"));

    // 2. Calling `&mut self` method on immutable struct -> E0401
    let imm_method = r#"
struct Counter { n: Int64 }
impl Counter {
    fn inc(&mut self) -> Unit { self.n = self.n + 1 }
}
fn main() -> Unit {
    let c = Counter { n: 0 }
    c.inc()
}
"#;
    let r2 = check_source("imm_method.velo", imm_method, CompileOptions::default());
    assert!(r2.diagnostics.items().iter().any(|d| d.code == "E0401"));

    // 3. Use-after-move of non-Copy struct containing `String` -> E0402
    let move_struct = r#"
struct Order { label: String, amount: Decimal }
impl Order {
    fn finish(self) -> Decimal { return self.amount }
}
fn main() -> Unit effects [io.stdout] {
    let o = Order { label: "INV-1", amount: 50.0 }
    let a = o.finish()
    print(a)
    print(o.amount)
}
"#;
    let r3 = check_source("move_struct.velo", move_struct, CompileOptions::default());
    assert!(r3.diagnostics.items().iter().any(|d| d.code == "E0402"));

    // 4. Calling `&mut self` while an immutable borrow `&c` is still live -> E0403
    let borrow_conflict = r#"
struct Counter { n: Int64 }
impl Counter {
    fn inc(&mut self) -> Unit { self.n = self.n + 1 }
    fn get(&self) -> Int64 { return self.n }
}
fn inspect(c: &Counter) -> Unit effects [io.stdout] { print(c.get()) }
fn main() -> Unit effects [io.stdout] {
    let mut c = Counter { n: 1 }
    let r = &c
    c.inc()
    inspect(r)
}
"#;
    let r4 = check_source("borrow_conflict.velo", borrow_conflict, CompileOptions::default());
    assert!(r4.diagnostics.items().iter().any(|d| d.code == "E0403"));

    // 5. Transitive Default-Deny effect violation on `impl` method -> E0501
    let effect_violation = r#"
struct Logger { code: Int64 }
impl Logger {
    fn emit(&self) -> Unit effects [io.stdout] { print(self.code) }
}
fn pure_caller() -> Unit {
    let l = Logger { code: 42 }
    l.emit()
}
fn main() -> Unit { pure_caller() }
"#;
    let r5 = check_source("method_effect.velo", effect_violation, CompileOptions::default());
    assert!(r5.diagnostics.items().iter().any(|d| d.code == "E0501"));
}
