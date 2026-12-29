//! Acceptance Tests AT-22 (VELO-SPEC-018, M15):
//! Structured Concurrency (`TaskGroup<T>` with default `fail_fast` policy and explicit `collect_all`),
//! `CancelToken` (`is_cancelled`, `check()` -> `AbiStatus::TaskCancelled = 11`),
//! Mandatory Cleanup Teardown Wait, Secondary Error Preservation, Default-Deny `concurrency.task` (`E0501`),
//! Ownership & Immutability (`E0401`/`E0402`/`W0101`), and Bit-for-Bit WASM vs LLVM Parity.

use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;

#[test]
fn at_22a_structured_task_group_success_and_struct_payloads_parity() {
    let src = r#"
struct Quote {
    sku: String,
    total: Decimal,
}

fn enqueue_quote(g: &mut TaskGroup<Quote>, sku: String, net: Decimal, tax: Decimal) -> Unit effects [concurrency.task] {
    g.spawn_with_cleanup(|tok| {
        tok.check()?
        return Ok(Quote { sku: sku, total: net * (1.00 + tax) })
    }, || {
        return Ok(())
    })
}

fn main() -> Result<Unit, Error> effects [io.stdout, concurrency.task] {
    let mut g = TaskGroup::<Quote>::new()
    enqueue_quote(&mut g, "A-1", 10.00, 0.10)
    enqueue_quote(&mut g, "B-2", 20.00, 0.20)
    assert(g.len() == 2)

    let report = g.run()
    assert(report.policy_name() == "fail_fast")
    assert(report.is_ok())
    assert(!report.is_err())
    assert(report.primary_error().is_none())
    assert(report.secondary_errors().is_empty())
    assert(report.completed_count() == 2)
    assert(report.cancelled_count() == 0)
    assert(report.cleanup_count() == 2)

    let quotes = report.results()?
    assert(quotes.len() == 2)
    assert(quotes[0].sku == "A-1")
    assert(quotes[0].total == 11.0000)
    assert(quotes[1].sku == "B-2")
    assert(quotes[1].total == 24.0000)

    let sum = quotes.map(|q| q.total).fold(0.00, |a, b| a + b)
    assert(sum == 35.0000)
    print(quotes[0].sku)
    print(sum)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at22a_task_group_success",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "A-1\n35.0000\n");
    }
}

#[test]
fn at_22b_fail_fast_cancels_siblings_waits_for_cleanups_and_preserves_secondary_errors_parity() {
    let src = r#"
fn main() -> Result<Unit, Error> effects [io.stdout, concurrency.task] {
    // 1. Default fail_fast: Task 0 succeeds, Task 1 fails (101), Task 2 is cancelled;
    //    ALL 3 cleanups wait & execute, preserving secondary errors 201 and 202.
    let mut g = TaskGroup::<Decimal>::new()
    g.spawn_with_cleanup(|tok| {
        assert(!tok.is_cancelled())
        tok.check()?
        return Ok(100.00)
    }, || {
        return Ok(())
    })
    g.spawn_with_cleanup(|_tok| {
        return Err(Error::from_code(101))
    }, || {
        return Err(Error::from_code(201))
    })
    g.spawn_with_cleanup(|_tok| {
        // Must NEVER run under fail_fast after sibling Task 1 failed
        assert(false)
        return Ok(999.00)
    }, || {
        return Err(Error::from_code(202))
    })

    let rep = g.run()
    assert(rep.is_err())
    assert(rep.results().is_err())
    assert(rep.primary_error().unwrap() == Error::from_code(101))
    assert(rep.completed_count() == 1)
    assert(rep.cancelled_count() == 1)
    assert(rep.cleanup_count() == 3)
    let secs = rep.secondary_errors()
    assert(secs.len() == 2)
    assert(secs[0].code() == 201)
    assert(secs[1].code() == 202)

    // 2. Explicit pre-run group cancellation (`g.cancel()`) triggers TaskCancelled (11)
    let mut g2 = TaskGroup::<Int64>::new()
    g2.spawn_with_cleanup(|_tok| {
        assert(false)
        return Ok(1)
    }, || {
        return Ok(())
    })
    g2.spawn_with_cleanup(|_tok| {
        assert(false)
        return Ok(2)
    }, || {
        return Ok(())
    })
    g2.cancel()
    let rep2 = g2.run()
    assert(rep2.is_err())
    assert(rep2.primary_error().unwrap() == Error::task_cancelled())
    assert(rep2.primary_error().unwrap().code() == 11)
    assert(rep2.cancelled_count() == 2)
    assert(rep2.cleanup_count() == 2)

    // 3. Cleanup-only failure when all work tasks succeeded promotes cleanup error to primary
    let mut g3 = TaskGroup::<Int64>::new()
    g3.spawn_with_cleanup(|_tok| {
        return Ok(7)
    }, || {
        return Err(Error::from_code(303))
    })
    let rep3 = g3.run()
    assert(rep3.is_err())
    assert(rep3.completed_count() == 1)
    assert(rep3.cleanup_count() == 1)
    assert(rep3.primary_error().unwrap().code() == 303)
    assert(rep3.secondary_errors().is_empty())

    print(rep.primary_error().unwrap().code())
    print(secs[0].code())
    print(secs[1].code())
    print(rep2.primary_error().unwrap().code())
    print(rep3.primary_error().unwrap().code())
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at22b_fail_fast_and_cleanups",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "101\n201\n202\n11\n303\n"
        );
    }
}

#[test]
fn at_22c_collect_all_policy_cooperative_token_and_parse_errors_parity() {
    let src = r#"
fn main() -> Result<Unit, Error> effects [io.stdout, concurrency.task] {
    // 1. `collect_all` executes all tasks and preserves secondary task errors
    let mut g = TaskGroup::<Decimal>::collect_all()
    g.spawn(|_tok| {
        let v = Decimal::parse("not-a-decimal")?
        return Ok(v)
    })
    g.spawn(|tok| {
        tok.check()?
        return Ok(42.50)
    })
    g.spawn(|_tok| {
        return Err(Error::task_failed())
    })

    let rep = g.run()
    assert(rep.policy_name() == "collect_all")
    assert(rep.is_err())
    assert(rep.completed_count() == 1)
    assert(rep.cancelled_count() == 0)
    // Primary error is AbiStatus::InvalidFormat (5) from Task 0; secondary is TaskFailed (12) from Task 2
    assert(rep.primary_error().unwrap().code() == 5)
    let secs = rep.secondary_errors()
    assert(secs.len() == 1)
    assert(secs[0] == Error::task_failed())
    assert(secs[0].code() == 12)

    // 2. Cooperative cancellation via `token.check()?` when group is cancelled under `collect_all`
    let mut g2 = TaskGroup::<Int64>::collect_all()
    g2.spawn(|tok| {
        assert(tok.is_cancelled())
        tok.check()?
        return Ok(1)
    })
    g2.spawn(|tok| {
        tok.check()?
        return Ok(2)
    })
    g2.cancel()
    let rep2 = g2.run()
    assert(rep2.is_err())
    assert(rep2.primary_error().unwrap().code() == 11)
    assert(rep2.cancelled_count() == 1)
    assert(rep2.secondary_errors().is_empty())

    print(rep.policy_name())
    print(rep.primary_error().unwrap().code())
    print(secs[0].code())
    print(rep2.primary_error().unwrap().code())
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at22c_collect_all_and_token",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "collect_all\n5\n12\n11\n"
        );
    }
}

#[test]
fn at_22d_enforces_default_deny_concurrency_effect_ownership_and_immutability() {
    // 1. Missing `effects [concurrency.task]` on direct TaskGroup use -> E0501
    let no_effect = r#"
fn main() -> Unit {
    let mut g = TaskGroup::<Int64>::new()
    g.spawn(|_t| Ok(1))
    let _r = g.run()
}
"#;
    let r1 = check_source("no_conc_effect.velo", no_effect, CompileOptions::default());
    assert!(
        r1.diagnostics.items().iter().any(|d| d.code == "E0501"),
        "expected E0501 for missing concurrency.task effect, got: {:?}",
        r1.diagnostics.items()
    );

    // 2. Transitive caller missing `effects [concurrency.task]` -> E0501
    let transitive_missing = r#"
fn worker() -> TaskReport<Int64> effects [concurrency.task] {
    let mut g = TaskGroup::<Int64>::new()
    g.spawn(|_t| Ok(1))
    return g.run()
}
fn main() -> Unit {
    let _r = worker()
}
"#;
    let r2 = check_source(
        "transitive_missing.velo",
        transitive_missing,
        CompileOptions::default(),
    );
    assert!(
        r2.diagnostics.items().iter().any(|d| d.code == "E0501"),
        "expected E0501 on transitive caller missing concurrency.task, got: {:?}",
        r2.diagnostics.items()
    );

    // 3. Parent hierarchical effect `effects [concurrency]` covers `concurrency.task`
    let parent_effect = r#"
fn main() -> Unit effects [concurrency] {
    let mut g = TaskGroup::<Int64>::new()
    g.spawn(|_t| Ok(1))
    let _r = g.run()
}
"#;
    let r3 = check_source("parent_effect.velo", parent_effect, CompileOptions::default());
    assert!(
        !r3.diagnostics.has_errors(),
        "expected parent `effects [concurrency]` to cover `concurrency.task`, got: {:?}",
        r3.diagnostics.items()
    );

    // 4. Spawning into immutable `let g` -> E0401
    let immut_spawn = r#"
fn main() -> Unit effects [concurrency.task] {
    let g = TaskGroup::<Int64>::new()
    g.spawn(|_t| Ok(1))
}
"#;
    let r4 = check_source("immut_spawn.velo", immut_spawn, CompileOptions::default());
    assert!(
        r4.diagnostics.items().iter().any(|d| d.code == "E0401"),
        "expected E0401 for spawning on immutable TaskGroup, got: {:?}",
        r4.diagnostics.items()
    );

    // 5. Reusing TaskGroup after `.run()` moved it -> E0402 (structured lifecycle safety!)
    let use_after_run = r#"
fn main() -> Unit effects [concurrency.task] {
    let mut g = TaskGroup::<Int64>::new()
    g.spawn(|_t| Ok(1))
    let _rep = g.run()
    let _n = g.len()
}
"#;
    let r5 = check_source("use_after_run.velo", use_after_run, CompileOptions::default());
    assert!(
        r5.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 for using TaskGroup after .run(), got: {:?}",
        r5.diagnostics.items()
    );

    // 6. Calling `.run()` through `&mut TaskGroup<T>` -> E0301
    let run_through_ref = r#"
fn bad_run(g: &mut TaskGroup<Int64>) -> TaskReport<Int64> effects [concurrency.task] {
    return g.run()
}
fn main() -> Unit {}
"#;
    let r6 = check_source("run_through_ref.velo", run_through_ref, CompileOptions::default());
    assert!(
        r6.diagnostics.items().iter().any(|d| d.code == "E0301"),
        "expected E0301 for calling .run() through a reference, got: {:?}",
        r6.diagnostics.items()
    );

    // 7. Discarding `report.results()` without handling `Result` -> W0101
    let unused_results = r#"
fn main() -> Unit effects [concurrency.task] {
    let mut g = TaskGroup::<Int64>::new()
    g.spawn(|_t| Ok(1))
    let rep = g.run()
    rep.results()
}
"#;
    let r7 = check_source("unused_results.velo", unused_results, CompileOptions::default());
    assert!(
        r7.diagnostics.items().iter().any(|d| d.code == "W0101"),
        "expected W0101 for unused TaskReport::results(), got: {:?}",
        r7.diagnostics.items()
    );
}
