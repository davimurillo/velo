//! Acceptance Tests AT-11 (Ownership, Borrowing, Lifetimes) and `?` Result Propagation.

use velo_acceptance_tests::compile_and_run;
use velo_driver::{CompileOptions, check_source};

#[test]
fn at_11a_rejects_use_after_move_and_move_in_loop() {
    let double_use = r#"
fn consume(s: String) -> Unit effects [io.stdout] {
    print(s)
}
fn main() -> Unit effects [io.stdout] {
    let token = "owned-secret"
    consume(token)
    consume(token)
}
"#;
    let res = check_source("uam.velo", double_use, CompileOptions::default());
    assert!(!res.succeeded());
    assert!(res.diagnostics.items().iter().any(|d| d.code == "E0402"));

    // Move inside while loop must be caught across backedge!
    let loop_move = r#"
fn consume(s: String) -> Unit effects [io.stdout] {
    print(s)
}
fn main() -> Unit effects [io.stdout] {
    let token = "once"
    let mut i = 0
    while i < 3 {
        consume(token)
        i = i + 1
    }
}
"#;
    let res_loop = check_source("loop_uam.velo", loop_move, CompileOptions::default());
    assert!(!res_loop.succeeded());
    assert!(res_loop.diagnostics.items().iter().any(|d| d.code == "E0402"));

    // Move inside one branch of `if` makes variable potentially moved after join
    let branch_move = r#"
fn consume(s: String) -> Unit effects [io.stdout] { print(s) }
fn main() -> Unit effects [io.stdout] {
    let s = "maybe"
    if true {
        consume(s)
    }
    print(s)
}
"#;
    let res_branch = check_source("branch_uam.velo", branch_move, CompileOptions::default());
    assert!(!res_branch.succeeded());
    assert!(res_branch.diagnostics.items().iter().any(|d| d.code == "E0402"));
}

#[test]
fn at_11b_rejects_mutable_aliasing_and_mutation_while_borrowed() {
    // 1. Two simultaneous mutable borrows in a call
    let two_mut = r#"
fn pair(a: &mut Int64, b: &mut Int64) -> Unit {}
fn main() -> Unit {
    let mut x = 1
    pair(&mut x, &mut x)
}
"#;
    let r1 = check_source("two_mut.velo", two_mut, CompileOptions::default());
    assert!(!r1.succeeded());
    assert!(r1.diagnostics.items().iter().any(|d| d.code == "E0403"));

    // 2. Mutable + immutable borrow simultaneously
    let mut_and_imm = r#"
fn pair(a: &mut Int64, b: &Int64) -> Unit {}
fn main() -> Unit {
    let mut x = 1
    let r = &mut x
    let s = &x
    pair(r, s)
}
"#;
    let r2 = check_source("mut_imm.velo", mut_and_imm, CompileOptions::default());
    assert!(!r2.succeeded());
    assert!(r2.diagnostics.items().iter().any(|d| d.code == "E0403"));

    // 3. Mutating a variable while an active immutable borrow is still live
    let mutate_borrowed = r#"
fn read(a: &Int64) -> Unit effects [io.stdout] { print(a) }
fn main() -> Unit effects [io.stdout] {
    let mut x = 10
    let r = &x
    x = 20
    read(r)
}
"#;
    let r3 = check_source("mut_while_borrowed.velo", mutate_borrowed, CompileOptions::default());
    assert!(!r3.succeeded());
    assert!(r3.diagnostics.items().iter().any(|d| d.code == "E0403"));

    // 4. Mutable borrow of immutable variable rejected with E0401
    let mut_borrow_imm = r#"
fn main() -> Unit {
    let x = 10
    let r = &mut x
    print(r)
}
"#;
    let r4 = check_source("mut_borrow_imm.velo", mut_borrow_imm, CompileOptions::default());
    assert!(!r4.succeeded());
    assert!(r4.diagnostics.items().iter().any(|d| d.code == "E0401"));
}

#[test]
fn at_11c_rejects_returning_reference_to_local_variable() {
    let dangle = r#"
fn bad_ref() -> &Int64 {
    let local_val = 99
    let r = &local_val
    return r
}
fn main() -> Unit {}
"#;
    let res = check_source("dangle.velo", dangle, CompileOptions::default());
    assert!(!res.succeeded());
    assert!(res.diagnostics.items().iter().any(|d| d.code == "E0404"));
}

#[test]
fn at_11d_allows_valid_borrows_nll_reinit_and_executes_in_wasm() {
    let valid = r#"
fn read_str(s: &String) -> Unit effects [io.stdout] {
    print(s)
}

fn read_mut(x: &mut Int64) -> Unit effects [io.stdout] {
    print(x)
}

fn pass_through(s: &String) -> &String {
    return s
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // Multiple simultaneous immutable borrows
    let msg = "shared-ok"
    let r1 = &msg
    let r2 = &msg
    read_str(pass_through(r1))
    read_str(r2)

    // Non-overlapping sequential mutable borrows (NLL)
    let mut counter = 10
    let m1 = &mut counter
    read_mut(m1)
    counter = 20
    let m2 = &mut counter
    read_mut(m2)

    // Re-initialization after move of `let mut String` restores ownership
    let mut label = "first"
    print(label)
    label = "second"
    print(&label)

    return Ok(())
}
"#;
    let out = compile_and_run("at11d_valid_ownership", valid, CompileOptions::default());
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "shared-ok\nshared-ok\n10\n20\nfirst\nsecond\n"
    );
}

#[test]
fn try_operator_propagates_ok_and_early_returns_err_in_wasm() {
    let src = r#"
fn safe_divide_and_double(a: Decimal, b: Decimal) -> Result<Decimal, DecimalError> {
    let q = a.div_exact(b)?
    return Ok(q * 2.0)
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let ok_res = safe_divide_and_double(1.0, 4.0)
    assert(ok_res.is_ok())
    let val = ok_res.unwrap()
    assert(val == 0.5)
    print(val)

    // 1 / 3 is non-terminating -> `?` must early-return Err without executing `* 2.0`
    let err_res = safe_divide_and_double(1.0, 3.0)
    assert(err_res.is_err())
    print("ERR_PROPAGATED")
    return Ok(())
}
"#;
    let out = compile_and_run("try_propagation", src, CompileOptions::default());
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0.500\nERR_PROPAGATED\n");
}
