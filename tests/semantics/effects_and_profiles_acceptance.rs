//! Acceptance Test AT-12: Default-Deny Transitive Effects (`E0501`) and Language Profiles (`E0502`).

use velo_driver::{CompileOptions, Profile, check_source};

#[test]
fn at_12a_rejects_direct_and_transitive_undeclared_effects() {
    // Direct call to `print` without `effects [io.stdout]`
    let direct = r#"
fn main() -> Unit {
    print("forbidden without effects")
}
"#;
    let r1 = check_source("direct_io.velo", direct, CompileOptions::default());
    assert!(!r1.succeeded());
    assert!(r1.diagnostics.items().iter().any(|d| d.code == "E0501"));

    // Transitive call chain: main -> mid -> leaf(effects [io.stdout])
    let transitive = r#"
fn leaf() -> Unit effects [io.stdout] {
    print("leaf")
}
fn mid() -> Unit {
    leaf()
}
fn main() -> Unit {
    mid()
}
"#;
    let r2 = check_source("trans_io.velo", transitive, CompileOptions::default());
    assert!(!r2.succeeded());
    let e0501_count = r2
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0501")
        .count();
    assert!(e0501_count >= 2, "both `mid` and `main` must report E0501");
}

#[test]
fn at_12b_hierarchical_parent_effect_subsumes_child_effect() {
    let ok = r#"
fn helper() -> Unit effects [io.stdout] {
    print("ok")
}
fn main() -> Unit effects [io] {
    helper()
}
"#;
    let r = check_source("parent_eff.velo", ok, CompileOptions::default());
    assert!(
        r.succeeded(),
        "parent `io` must cover `io.stdout`: {}",
        r.diagnostics.render_text(&r.source_map)
    );
}

#[test]
fn at_12c_profiles_gate_low_level_effects_and_pro_enforces_result_strictness() {
    let hw_src = r#"
fn write_reg() -> Unit effects [hw.mmio] {}
fn main() -> Unit effects [hw.mmio] {
    write_reg()
}
"#;
    // Easy & Pro forbid hw.mmio / sys.unsafe with E0502
    for profile in [Profile::Easy, Profile::Pro] {
        let opts = CompileOptions {
            profile,
            ..CompileOptions::default()
        };
        let r = check_source("hw.velo", hw_src, opts);
        assert!(!r.succeeded());
        assert!(r.diagnostics.items().iter().any(|d| d.code == "E0502"));
    }

    // Systems profile allows hw.mmio while preserving all other checks
    let r_sys = check_source(
        "hw.velo",
        hw_src,
        CompileOptions {
            profile: Profile::Systems,
            ..CompileOptions::default()
        },
    );
    assert!(r_sys.succeeded());

    // Pro profile automatically elevates W0101 unused Result to error
    let unused_res = r#"
fn work() -> Result<Int64, Error> { return Ok(1) }
fn main() -> Unit {
    work()
}
"#;
    let easy_r = check_source("res.velo", unused_res, CompileOptions::default());
    assert!(easy_r.succeeded());
    assert_eq!(easy_r.diagnostics.warning_count(), 1);

    let pro_r = check_source(
        "res.velo",
        unused_res,
        CompileOptions {
            profile: Profile::Pro,
            ..CompileOptions::default()
        },
    );
    assert!(!pro_r.succeeded());
    assert_eq!(pro_r.diagnostics.error_count(), 1);
}
