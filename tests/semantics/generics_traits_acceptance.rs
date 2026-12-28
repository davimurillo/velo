//! Acceptance Tests AT-19 (VELO-ADR-007, VELO-SPEC-015, M12):
//! Monomorphized Generics (`struct`, `enum`, `fn`, `impl`), `trait` / `impl Trait for Type`,
//! Conditional Generic Trait Impls, Trait Bounds (`E0320`–`E0325`), Structural Copy/Move,
//! Transitive Effects, Exhaustive `match`, and Bit-for-Bit WASM/WASI vs LLVM Native Parity.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;

#[test]
fn at_19a_generic_structs_enums_functions_and_type_inference_parity() {
    let src = r#"
struct Pair<A, B> {
    first: A,
    second: B,
}

impl<A, B> Pair<A, B> {
    fn new(first: A, second: B) -> Self {
        return Self { first, second }
    }
}

struct Holder<T> {
    item: T,
}

enum Either<L, R> {
    Left(L),
    Right(R),
}

impl<L, R> Either<L, R> {
    fn is_left(&self) -> Bool {
        return match self {
            Either::Left(_) => true,
            Either::Right(_) => false,
        }
    }
}

fn identity<T>(x: T) -> T {
    return x
}

fn swap_pair<A, B>(p: Pair<A, B>) -> Pair<B, A> {
    return Pair::<B, A> {
        first: p.second,
        second: p.first,
    }
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. Generic function inference & turbofish across Int64, Decimal, String
    let a = identity(10)
    let b = identity::<Decimal>(0.1) + identity(0.2)
    let s = identity("VELO-M12")
    assert(a == 10)
    assert(b == 0.3)
    assert(s == "VELO-M12")

    // 2. Generic struct construction (associated fn + inferred literal) and generic swap
    let p1 = Pair::<Int64, Decimal>::new(7, 42.50)
    let p2 = swap_pair(p1)
    assert(p2.first == 42.50)
    assert(p2.second == 7)

    // Inferred struct literal
    let h = Holder { item: p2 }
    assert(h.item.first == 42.50)

    // 3. Generic enum with exhaustive match and generic impl
    let e_ok: Either<String, Decimal> = Either::<String, Decimal>::Right(99.95)
    let e_err: Either<String, Decimal> = Either::<String, Decimal>::Left("DECLINED")
    assert(!e_ok.is_left())
    assert(e_err.is_left())

    let v1 = match &e_ok {
        Either::Left(_) => 0.00,
        Either::Right(d) => d,
    }
    let v2 = match &e_err {
        Either::Left(msg) => msg,
        Either::Right(_) => "OK",
    }
    assert(v1 == 99.95)
    assert(v2 == "DECLINED")

    print(b)
    print(h.item.first)
    print(v1)
    print(v2)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at19a_generics_parity",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "0.3\n42.50\n99.95\nDECLINED\n"
        );
    }
}

#[test]
fn at_19b_traits_bounds_conditional_impls_and_builtin_impls_parity() {
    let src = r#"
trait Priced {
    fn price(&self) -> Decimal
}

trait Named {
    fn name(&self) -> String
}

trait Combinable {
    fn add_same(&self, other: &Self) -> Self
}

struct Line {
    title: String,
    amount: Decimal,
}

impl Priced for Line {
    fn price(&self) -> Decimal {
        return self.amount
    }
}

impl Named for Line {
    fn name(&self) -> String {
        return self.title
    }
}

struct Points {
    n: Int64,
}

impl Combinable for Points {
    fn add_same(&self, other: &Self) -> Self {
        return Self { n: self.n + other.n }
    }
}

impl Priced for Decimal {
    fn price(&self) -> Decimal {
        return *self
    }
}

struct Wrapper<T> {
    inner: T,
}

impl<T: Priced> Priced for Wrapper<T> {
    fn price(&self) -> Decimal {
        return self.inner.price()
    }
}

fn total_priced<A: Priced, B: Priced>(a: &A, b: &B) -> Decimal {
    return a.price() + b.price()
}

fn describe_priced<T: Priced + Named>(x: &T) -> Decimal effects [io.stdout] {
    print(x.name())
    return x.price()
}

fn double_item<T: Combinable>(x: &T) -> T {
    return x.add_same(x)
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let l1 = Line { title: "LIC-PRO", amount: 120.00 }
    let p_l1 = describe_priced(&l1)
    assert(p_l1 == 120.00)

    // Conditional generic trait impl (`Wrapper<Line>: Priced` because `Line: Priced`)
    let w = Wrapper::<Line> { inner: l1 }
    let tax = 21.60
    let total = total_priced(&w, &tax)
    assert(total == 141.60)

    // `Self` substitution inside trait signatures (`Combinable::add_same`)
    let pts = Points { n: 21 }
    let doubled = double_item(&pts)
    assert(doubled.n == 42)

    print(total)
    print(doubled.n)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at19b_traits_and_bounds",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "LIC-PRO\n141.60\n42\n"
        );
    }
}

#[test]
fn at_19c_rejects_trait_contract_and_generic_bound_violations() {
    // 1. Missing required trait method -> E0320
    let missing_method = r#"
trait Summary {
    fn a(&self) -> Int64
    fn b(&self) -> Int64
}
struct Doc { x: Int64 }
impl Summary for Doc {
    fn a(&self) -> Int64 { return self.x }
}
fn main() -> Unit {}
"#;
    let r1 = check_source("missing_method.velo", missing_method, CompileOptions::default());
    assert!(
        r1.diagnostics.items().iter().any(|d| d.code == "E0320"),
        "expected E0320, got: {:?}",
        r1.diagnostics.items()
    );

    // 2. Signature mismatch, extra unknown method, and extra undeclared effect -> E0321
    let bad_sig = r#"
trait Metric {
    fn score(&self) -> Decimal
}
struct Bad { n: Int64 }
impl Metric for Bad {
    fn score(&self) -> Int64 effects [io.stdout] {
        print(self.n)
        return self.n
    }
    fn ghost(&self) -> Int64 { return 0 }
}
fn main() -> Unit {}
"#;
    let r2 = check_source("bad_sig.velo", bad_sig, CompileOptions::default());
    let e0321_count = r2
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0321")
        .count();
    assert!(
        e0321_count >= 3,
        "expected >=3 E0321 (ret type, extra effect, unknown method), got {e0321_count}: {:?}",
        r2.diagnostics.items()
    );

    // 3. Duplicate `impl Trait for Type` -> E0322
    let dup_impl = r#"
trait Tag { fn id(&self) -> Int64 }
struct Item { k: Int64 }
impl Tag for Item { fn id(&self) -> Int64 { return self.k } }
impl Tag for Item { fn id(&self) -> Int64 { return self.k } }
fn main() -> Unit {}
"#;
    let r3 = check_source("dup_impl.velo", dup_impl, CompileOptions::default());
    assert!(
        r3.diagnostics.items().iter().any(|d| d.code == "E0322"),
        "expected E0322, got: {:?}",
        r3.diagnostics.items()
    );

    // 4. Unsatisfied trait bound (direct AND through conditional `Wrapper<String>`) -> E0323
    let bad_bound = r#"
trait Valued { fn value(&self) -> Decimal }
struct Wrapper<T> { inner: T }
impl<T: Valued> Valued for Wrapper<T> {
    fn value(&self) -> Decimal { return self.inner.value() }
}
fn read_val<T: Valued>(x: &T) -> Decimal { return x.value() }
fn main() -> Unit {
    let w = Wrapper::<String> { inner: "not-valued" }
    let _v = read_val(&w)
}
"#;
    let r4 = check_source("bad_bound.velo", bad_bound, CompileOptions::default());
    assert!(
        r4.diagnostics.items().iter().any(|d| d.code == "E0323"),
        "expected E0323, got: {:?}",
        r4.diagnostics.items()
    );

    // 5. Uninferable generic type argument -> E0324
    let uninferable = r#"
fn make_zero<T>() -> Int64 { return 0 }
fn main() -> Unit {
    let _z = make_zero()
}
"#;
    let r5 = check_source("uninferable.velo", uninferable, CompileOptions::default());
    assert!(
        r5.diagnostics.items().iter().any(|d| d.code == "E0324"),
        "expected E0324, got: {:?}",
        r5.diagnostics.items()
    );

    // 6. Undefined trait in generic bound -> E0203
    let undef_trait = r#"
fn f<T: GhostTrait>(x: T) -> T { return x }
fn main() -> Unit { let _a = f(1) }
"#;
    let r6 = check_source("undef_trait.velo", undef_trait, CompileOptions::default());
    assert!(
        r6.diagnostics.items().iter().any(|d| d.code == "E0203"),
        "expected E0203, got: {:?}",
        r6.diagnostics.items()
    );
}

#[test]
fn at_19d_preserves_copy_vs_move_ownership_effects_and_match_exhaustiveness_in_generics() {
    // 1. Pair<Int64, Decimal> is Copy (usable twice); Pair<String, Decimal> is Move (E0402)
    let copy_ok = r#"
struct Pair<A, B> { a: A, b: B }
fn take_pair<A, B>(p: Pair<A, B>) -> B { return p.b }
fn main() -> Unit {
    let p = Pair::<Int64, Decimal> { a: 1, b: 2.50 }
    let x = take_pair(p)
    let y = take_pair(p)
    assert(x + y == 5.00)
}
"#;
    let r_copy = check_source("copy_ok.velo", copy_ok, CompileOptions::default());
    assert!(
        r_copy.succeeded(),
        "Pair<Int64, Decimal> should be Copy: {:?}",
        r_copy.diagnostics.items()
    );

    let move_err = r#"
struct Pair<A, B> { a: A, b: B }
fn take_pair<A, B>(p: Pair<A, B>) -> B { return p.b }
fn main() -> Unit {
    let p = Pair::<String, Decimal> { a: "owned", b: 2.50 }
    let _x = take_pair(p)
    let _y = take_pair(p)
}
"#;
    let r_move = check_source("move_err.velo", move_err, CompileOptions::default());
    assert!(
        r_move.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "Pair<String, Decimal> must enforce Move E0402, got: {:?}",
        r_move.diagnostics.items()
    );

    // 2. Transitive Default-Deny effect through generic function -> E0501
    let eff_err = r#"
trait Printable { fn show(&self) -> Unit effects [io.stdout] }
struct Note { text: String }
impl Printable for Note {
    fn show(&self) -> Unit effects [io.stdout] { print(self.text) }
}
fn emit<T: Printable>(x: &T) -> Unit effects [io.stdout] { x.show() }
fn main() -> Unit {
    let n = Note { text: "oops" }
    emit(&n)
}
"#;
    let r_eff = check_source("eff_err.velo", eff_err, CompileOptions::default());
    assert!(
        r_eff.diagnostics.items().iter().any(|d| d.code == "E0501"),
        "expected E0501 for transitive effect through generic fn, got: {:?}",
        r_eff.diagnostics.items()
    );

    // 3. Exhaustive match enforced on generic enum -> E0310
    let match_err = r#"
enum Either<L, R> { Left(L), Right(R) }
fn main() -> Unit {
    let e: Either<Int64, Decimal> = Either::<Int64, Decimal>::Left(1)
    let _x = match e {
        Either::Left(n) => n,
    }
}
"#;
    let r_match = check_source("match_err.velo", match_err, CompileOptions::default());
    assert!(
        r_match.diagnostics.items().iter().any(|d| d.code == "E0310"),
        "expected E0310 for non-exhaustive generic enum match, got: {:?}",
        r_match.diagnostics.items()
    );
}
