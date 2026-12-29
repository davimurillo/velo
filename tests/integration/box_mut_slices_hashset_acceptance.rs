//! Acceptance Tests for M18 (`VELO-SPEC-021`):
//! - `AT-25a`: Bit-for-bit WASM vs LLVM Native parity (`O0`/`O1`) for `Box<T>` (primitives,
//!   `Decimal`, structs with `.as_ref()` / `.as_mut()` / `.set()` / `.into_inner()` / `*b`),
//!   recursive `enum Expr` exact-Decimal AST evaluator evaluated multiple times via `&Expr`,
//!   and recursive linked list `struct Node { val, next: Option<Box<Node>> }`.
//! - `AT-25b`: Bit-for-bit WASM vs LLVM parity (`O0`/`O1`) for `&mut [T]` (`as_mut_slice`,
//!   `slice_mut`, sub-slice `ms[a..b]`, `ms[i] = val`, `ms.swap(i, j)` in-place sort, `v.swap(i, j)`,
//!   `ms.as_slice()`, `for x in ms`, NLL release) and deterministic insertion-ordered `HashSet<T>`
//!   (`String`, `UInt32`, canonical `Decimal` `1.0 == 1.00`, `insert`/`contains`/`remove`/`to_vec`/`for`)
//!   + `velo fmt --check` on `examples/box_slices_and_hashset.velo`.
//! - `AT-25c`: Deterministic runtime traps (`AbiStatus::IndexOutOfBounds = 9`) in BOTH WASM
//!   and LLVM (`O0`/`O1`) for `ms[i] = val`, `ms.swap(i, j)`, `v.swap(i, j)`, and `v.slice_mut(a, b)`.
//! - `AT-25d`: Static negative diagnostics: direct recursion without `Box` (`E0311`), mutating
//!   immutable `&[T]` / `Box` / `HashSet` (`E0401`), use-after-`into_inner` / `*b` on non-Copy
//!   (`E0402`), mutable aliasing on `&mut [T]` and `Box::as_ref` during `set` (`E0403`),
//!   returning dangling `&mut [T]` or `b.as_ref()` (`E0404`), `Box<&Int64>` and struct holding
//!   `&mut [T]` (`E0312`), and `HashSet<Float64>` (`E0313`).

use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;
use velo_rt_abi::AbiStatus;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn velo_bin() -> PathBuf {
    let dbg = repo_root().join("target/debug/velo");
    if dbg.exists() {
        dbg
    } else {
        repo_root().join("target/release/velo")
    }
}

#[test]
fn at_25a_box_recursive_enum_ast_and_linked_list_parity() {
    let src = r#"
enum Expr {
    Lit(Decimal),
    Neg(Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
}

fn eval(e: &Expr) -> Decimal {
    match e {
        Expr::Lit(v) => v,
        Expr::Neg(inner) => -eval(inner.as_ref()),
        Expr::Add(lhs, rhs) => eval(lhs.as_ref()) + eval(rhs.as_ref()),
        Expr::Mul(lhs, rhs) => eval(lhs.as_ref()) * eval(rhs.as_ref()),
    }
}

struct Node {
    val: Int64,
    next: Option<Box<Node>>,
}

fn sum_list(node: &Node) -> Int64 {
    let rest = match &node.next {
        Some(nb) => sum_list(nb.as_ref()),
        None => 0,
    }
    return node.val + rest
}

struct Accumulator {
    count: Int64,
    total: Decimal,
}

impl Accumulator {
    fn record(&mut self, amount: Decimal) -> Unit {
        self.count = self.count + 1
        self.total = self.total + amount
    }
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // Primitive & Decimal Box with `*b`, `.set()`, `.as_ref()`, `.into_inner()`
    let mut bi = Box::<Int64>::new(10)
    assert(*bi == 10)
    bi.set(25)
    assert(*bi == 25)
    assert(*bi.as_ref() == 25)
    let raw_i = bi.into_inner()
    assert(raw_i == 25)

    let bd = Box::new(0.1)
    let bd2 = Box::new(0.2)
    assert(*bd + *bd2 == 0.3)

    // Mutable struct in Box via `.as_mut()` and `.set()`
    let mut acc = Box::new(Accumulator { count: 0, total: 0.0 })
    acc.as_mut().record(0.1)
    acc.as_mut().record(0.2)
    assert(acc.as_ref().count == 2)
    assert(acc.as_ref().total == 0.3)
    acc.set(Accumulator { count: 1, total: 9.99 })
    let final_acc = acc.into_inner()
    assert(final_acc.count == 1)
    assert(final_acc.total == 9.99)

    // Recursive AST evaluated TWICE through `&Expr` without consuming it
    let tree = Expr::Mul(
        Box::new(Expr::Add(
            Box::new(Expr::Lit(0.1)),
            Box::new(Expr::Lit(0.2)),
        )),
        Box::new(Expr::Neg(Box::new(Expr::Lit(4.0)))),
    )
    let first = eval(&tree)
    let second = eval(&tree)
    assert(first == -1.2)
    assert(second == -1.2)

    // Recursive linked list `Option<Box<Node>>`
    let head = Node {
        val: 3,
        next: Some(Box::new(Node {
            val: 7,
            next: Some(Box::new(Node {
                val: 11,
                next: None,
            })),
        })),
    }
    assert(sum_list(&head) == 21)

    print(raw_i)
    print(final_acc.total)
    print(first)
    print(sum_list(&head))
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_25a.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_25a failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "25\n9.99\n-1.20\n21"
        );
    }
}

#[test]
fn at_25b_mut_slices_and_hashset_parity_plus_fmt_check() {
    let src = r#"
fn sort_slice(buf: &mut [Int64]) -> Unit {
    let n = buf.len()
    let mut i = 0
    while i < n {
        let mut j = i + 1
        while j < n {
            if buf[j] < buf[i] {
                buf.swap(i, j)
            }
            j = j + 1
        }
        i = i + 1
    }
}

fn sum_immut(s: &[Int64]) -> Int64 {
    let mut acc = 0
    for x in s {
        acc = acc + x
    }
    return acc
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. `&mut [Int64]`: index write, sub-slice, swap, as_slice, for-loop, and NLL release
    let mut v: Vec<Int64> = [50, 10, 40, 20, 30]
    let mut mid = v.slice_mut(1, 4)
    assert(mid.len() == 3)
    assert(!mid.is_empty())
    assert(mid.get(1).unwrap() == 40)
    assert(mid.get(3).is_none())
    mid[1] = 45
    let mut sub = mid[0..2]
    sub.swap(0, 1)
    assert(sub[0] == 45)
    assert(sub[1] == 10)

    // After NLL release of `sub` and `mid`, `v` reflects in-place edits: [50, 45, 10, 20, 30]
    assert(v[1] == 45)
    assert(v[2] == 10)
    v.swap(0, 4)
    // Now [30, 45, 10, 20, 50]
    let mut full = v.as_mut_slice()
    let full_len = full.len()
    sort_slice(full[0..full_len])
    let mut loop_sum = 0
    for item in full {
        loop_sum = loop_sum + item
    }
    assert(loop_sum == 155)
    assert(sum_immut(full.as_slice()) == 155)

    // Verify backing Vec is sorted after NLL
    assert(v[0] == 10)
    assert(v[1] == 20)
    assert(v[2] == 30)
    assert(v[3] == 45)
    assert(v[4] == 50)

    // 2. Deterministic insertion-ordered `HashSet<String>` (contains does NOT move String)
    let mut names = HashSet::<String>::new()
    assert(names.is_empty())
    assert(names.insert("alpha"))
    assert(names.insert("beta"))
    assert(names.insert("gamma"))
    assert(!names.insert("beta"))
    assert(names.len() == 3)

    let probe = "beta"
    assert(names.contains(probe))
    assert(probe == "beta")
    assert(names.remove("beta"))
    assert(!names.remove("beta"))
    assert(!names.contains("beta"))
    assert(names.len() == 2)

    let vec_names = names.to_vec()
    assert(vec_names.len() == 2)
    assert(vec_names[0] == "alpha")
    assert(vec_names[1] == "gamma")

    for name in &names {
        print(name)
    }

    // 3. `HashSet<UInt32>` and canonical `HashSet<Decimal>` (`1.0 == 1.00`)
    let mut ids = HashSet::<UInt32>::new()
    assert(ids.insert(7u32))
    assert(ids.insert(42u32))
    assert(!ids.insert(7u32))
    assert(ids.contains(42u32))
    let mut id_sum: UInt32 = 0u32
    for id in ids {
        id_sum = id_sum + id
    }
    assert(id_sum == 49u32)

    let mut prices = HashSet::<Decimal>::new()
    assert(prices.insert(1.0))
    assert(!prices.insert(1.00))
    assert(prices.insert(2.50))
    assert(prices.contains(1.000))
    assert(prices.len() == 2)

    print(loop_sum)
    print(id_sum)
    print(prices.len())
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_25b.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_25b failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "alpha\ngamma\n155\n49\n2"
        );
    }

    // Verify canonical formatting on the M18 reference example
    let fmt_out = Command::new(velo_bin())
        .args([
            "fmt",
            "--check",
            repo_root()
                .join("examples/box_slices_and_hashset.velo")
                .to_str()
                .unwrap(),
        ])
        .output()
        .expect("run velo fmt --check");
    assert!(
        fmt_out.status.success(),
        "`velo fmt --check examples/box_slices_and_hashset.velo` failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&fmt_out.stdout),
        String::from_utf8_lossy(&fmt_out.stderr)
    );
}

#[test]
fn at_25c_mut_slice_and_swap_bounds_traps_deterministically() {
    let cases: [(&str, &str); 5] = [
        (
            "mut_slice_write_oob.velo",
            "fn main() -> Unit {\n    let mut v: Vec<Int64> = [1, 2, 3]\n    let mut s = v.as_mut_slice()\n    s[3] = 99\n}\n",
        ),
        (
            "mut_slice_write_neg.velo",
            "fn main() -> Unit {\n    let mut v: Vec<Int64> = [1, 2, 3]\n    let mut s = v.as_mut_slice()\n    s[-1] = 99\n}\n",
        ),
        (
            "mut_slice_swap_oob.velo",
            "fn main() -> Unit {\n    let mut v: Vec<Int64> = [1, 2, 3]\n    let mut s = v.as_mut_slice()\n    s.swap(0, 3)\n}\n",
        ),
        (
            "vec_swap_oob.velo",
            "fn main() -> Unit {\n    let mut v: Vec<Int64> = [1, 2, 3]\n    v.swap(2, 5)\n}\n",
        ),
        (
            "vec_slice_mut_oob.velo",
            "fn main() -> Unit {\n    let mut v: Vec<Int64> = [1, 2, 3]\n    let _s = v.slice_mut(2, 5)\n}\n",
        ),
    ];

    for (name, src) in cases {
        for opt_level in [OptLevel::O0, OptLevel::O1] {
            let out = assert_wasm_and_native_parity(
                name,
                src,
                CompileOptions {
                    opt_level,
                    ..CompileOptions::default()
                },
            );
            assert!(
                !out.status.success(),
                "{name} should trap with IndexOutOfBounds at {opt_level:?}"
            );
            assert_eq!(
                out.status.code(),
                Some(AbiStatus::IndexOutOfBounds as i32),
                "{name} exited with {:?}, expected {} (IndexOutOfBounds)",
                out.status.code(),
                AbiStatus::IndexOutOfBounds as i32
            );
        }
    }
}

#[test]
fn at_25d_rejects_recursive_without_box_mutability_aliasing_dangling_and_bad_types() {
    // 1. Direct recursive enum without Box -> E0311
    let direct_rec = r#"
enum Bad {
    Loop(Bad),
}
fn main() -> Unit {}
"#;
    let r1 = check_source("direct_rec.velo", direct_rec, CompileOptions::default());
    assert!(
        r1.diagnostics.items().iter().any(|d| d.code == "E0311"),
        "expected E0311 for direct recursion without Box, got: {:?}",
        r1.diagnostics.items()
    );

    // 2. Immutable slice mutation / immutable Box::set / immutable HashSet::insert -> E0401
    let immut_err = r#"
fn main() -> Unit {
    let v: Vec<Int64> = [1, 2, 3]
    let s = v.as_slice()
    s[0] = 9
    s.swap(0, 1)
    let _ms = v.as_mut_slice()
    let b = Box::new(10)
    b.set(20)
    let hs = HashSet::<Int64>::new()
    let _ok = hs.insert(1)
}
"#;
    let r2 = check_source("immut_err.velo", immut_err, CompileOptions::default());
    let e0401_count = r2
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0401")
        .count();
    assert!(
        e0401_count >= 5,
        "expected >=5 E0401 diagnostics, got {e0401_count}: {:?}",
        r2.diagnostics.items()
    );

    // 3. Use after `Box::into_inner` and `*b` on non-Copy `Box<String>` -> E0402
    let move_after_into = r#"
fn main() -> Unit {
    let b = Box::new(42)
    let _v = b.into_inner()
    let _again = *b
}
"#;
    let r3a = check_source("move_into.velo", move_after_into, CompileOptions::default());
    assert!(
        r3a.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 after Box::into_inner, got: {:?}",
        r3a.diagnostics.items()
    );

    let deref_non_copy = r#"
fn main() -> Unit {
    let b = Box::new("hello")
    let _s = *b
}
"#;
    let r3b = check_source("deref_non_copy.velo", deref_non_copy, CompileOptions::default());
    assert!(
        r3b.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 on `*b` for non-Copy Box<String>, got: {:?}",
        r3b.diagnostics.items()
    );

    let move_mut_slice = r#"
fn main() -> Unit {
    let mut v: Vec<Int64> = [1, 2, 3]
    let mut ms1 = v.as_mut_slice()
    let mut ms2 = ms1
    ms2[0] = 9
    ms1[1] = 8
}
"#;
    let r3c = check_source("move_mut_slice.velo", move_mut_slice, CompileOptions::default());
    assert!(
        r3c.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 when reusing moved `&mut [T]`, got: {:?}",
        r3c.diagnostics.items()
    );

    // 4. Mutable aliasing on `&mut [T]` and `b.as_ref()` overlapping `b.set()` -> E0403
    let alias_slice = r#"
fn main() -> Unit {
    let mut v: Vec<Int64> = [1, 2, 3]
    let mut ms = v.as_mut_slice()
    let _len_conflict = v.len()
    ms[0] = 7
}
"#;
    let r4a = check_source("alias_slice.velo", alias_slice, CompileOptions::default());
    assert!(
        r4a.diagnostics.items().iter().any(|d| d.code == "E0403"),
        "expected E0403 when reading Vec while &mut [T] is active, got: {:?}",
        r4a.diagnostics.items()
    );

    let alias_box = r#"
fn main() -> Unit {
    let mut b = Box::new(10)
    let r = b.as_ref()
    b.set(20)
    let _use = *r
}
"#;
    let r4b = check_source("alias_box.velo", alias_box, CompileOptions::default());
    assert!(
        r4b.diagnostics.items().iter().any(|d| d.code == "E0403"),
        "expected E0403 when mutating Box while b.as_ref() is active, got: {:?}",
        r4b.diagnostics.items()
    );

    // 5. Returning dangling `&mut [T]` or `b.as_ref()` to local Vec/Box -> E0404
    let dangle_slice = r#"
fn bad_slice() -> &mut [Int64] {
    let mut v: Vec<Int64> = [1, 2]
    return v.as_mut_slice()
}
fn main() -> Unit {}
"#;
    let r5a = check_source("dangle_slice.velo", dangle_slice, CompileOptions::default());
    assert!(
        r5a.diagnostics.items().iter().any(|d| d.code == "E0404"),
        "expected E0404 when returning &mut [T] borrowing local Vec, got: {:?}",
        r5a.diagnostics.items()
    );

    let dangle_box = r#"
fn bad_box_ref() -> &Int64 {
    let b = Box::new(99)
    return b.as_ref()
}
fn main() -> Unit {}
"#;
    let r5b = check_source("dangle_box.velo", dangle_box, CompileOptions::default());
    assert!(
        r5b.diagnostics.items().iter().any(|d| d.code == "E0404"),
        "expected E0404 when returning b.as_ref() borrowing local Box, got: {:?}",
        r5b.diagnostics.items()
    );

    // 6. Storing reference inside Box or `&mut [T]` inside struct -> E0312
    let borrow_escape = r#"
struct Holder {
    buf: &mut [Int64],
}
fn main() -> Unit {
    let x = 10
    let _b = Box::new(&x)
}
"#;
    let r6 = check_source("borrow_escape.velo", borrow_escape, CompileOptions::default());
    let e0312_count = r6
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0312")
        .count();
    assert!(
        e0312_count >= 2,
        "expected >=2 E0312 diagnostics for struct with &mut [T] and Box<&Int64>, got {e0312_count}: {:?}",
        r6.diagnostics.items()
    );

    // 7. Invalid HashSet element type `HashSet<Float64>` -> E0313
    let bad_set = r#"
fn main() -> Unit {
    let _s = HashSet::<Float64>::new()
}
"#;
    let r7 = check_source("bad_set.velo", bad_set, CompileOptions::default());
    assert!(
        r7.diagnostics.items().iter().any(|d| d.code == "E0313"),
        "expected E0313 for HashSet<Float64>, got: {:?}",
        r7.diagnostics.items()
    );
}
