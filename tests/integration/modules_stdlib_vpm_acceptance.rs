//! Acceptance Tests AT-16 (VELO-SPEC-012, M9):
//! Multi-file `import`s, Strict `pub` Visibility (`E0206`), Cycle Detection (`E0205`),
//! Missing Module (`E0204`), `standard_library/core` (`std::math`, `std::finance`),
//! Local `path` Dependencies, Deterministic `velo.lock` (SHA-256), and WASM/LLVM Parity.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_file, check_source};

fn velo_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/debug/velo")
}

#[test]
fn at_16a_stdlib_math_and_finance_parity_wasm_and_llvm() {
    let src = r#"
import std::math { abs_i64, min_i64, max_dec, clamp_dec }
import std::finance { TaxMode, compute_tax, apply_discount, split_installment }

fn main() -> Result<Unit, Error> effects [io.stdout] {
    assert(abs_i64(-42) == 42)
    assert(min_i64(7, 3) == 3)
    assert(max_dec(0.1 + 0.2, 0.25) == 0.3)
    assert(clamp_dec(250.00, 10.00, 100.00) == 100.00)

    let discounted = apply_discount(200.00, 0.15, RoundingMode::HALF_EVEN).unwrap()
    assert(discounted == 170.00)

    let excl = compute_tax(discounted, 0.18, TaxMode::Exclusive, RoundingMode::HALF_EVEN).unwrap()
    assert(excl.tax == 30.60)
    assert(excl.gross == 200.60)

    let incl = compute_tax(excl.gross, 0.18, TaxMode::Inclusive, RoundingMode::HALF_EVEN).unwrap()
    assert(incl.net == 170.00)
    assert(incl.tax == 30.60)

    let part = split_installment(excl.gross, 3, RoundingMode::HALF_EVEN).unwrap()
    assert(part == 66.87)

    print(discounted)
    print(excl.gross)
    print(incl.net)
    print(part)
    return Ok(())
}
"#;
    let out = assert_wasm_and_native_parity("at16a_stdlib_parity", src, CompileOptions::default());
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "170.00\n200.60\n170.00\n66.87\n"
    );
}

#[test]
fn at_16b_multi_file_project_path_dep_velo_test_and_lockfile_integrity() {
    let tmp = std::env::temp_dir().join(format!("velo_at16b_proj_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    // 1. Local path dependency package `fx_kit` (has private `helper()` to test namespace isolation)
    let fx_dir = tmp.join("fx_kit");
    fs::create_dir_all(fx_dir.join("src")).unwrap();
    fs::write(
        fx_dir.join("velo.toml"),
        "[package]\nname = \"fx_kit\"\nversion = \"0.2.0\"\n[build]\nentry = \"src/lib.velo\"\n",
    )
    .unwrap();
    fs::write(
        fx_dir.join("src/lib.velo"),
        r#"
fn helper() -> Decimal {
    return 3.75
}

pub fn usd_to_pen(usd: Money<USD>) -> Result<Money<PEN>, DecimalError> {
    let rate = Rate::<USD, PEN>::new(helper())
    return usd.convert(rate, 2, RoundingMode::HALF_EVEN)
}
"#,
    )
    .unwrap();

    // 2. Main project `invoice_app` with nested module `src/billing/pricing.velo` ALSO defining private `helper()`
    let app_dir = tmp.join("invoice_app");
    fs::create_dir_all(app_dir.join("src/billing")).unwrap();
    fs::create_dir_all(app_dir.join("tests")).unwrap();
    fs::write(
        app_dir.join("velo.toml"),
        "[package]\nname = \"invoice_app\"\nversion = \"0.2.0\"\nprofile = \"easy\"\n\n[build]\ntarget = \"wasm32-wasi\"\nentry = \"src/main.velo\"\n\n[dependencies]\nfx_kit = { path = \"../fx_kit\" }\n",
    )
    .unwrap();
    fs::write(
        app_dir.join("src/billing/pricing.velo"),
        r#"
import std::finance { TaxMode, compute_tax }

fn helper() -> Decimal {
    return 0.18
}

pub fn gross_usd(net: Decimal) -> Money<USD> {
    let bd = compute_tax(net, helper(), TaxMode::Exclusive, RoundingMode::HALF_EVEN).unwrap()
    return Money::<USD>::new(bd.gross)
}
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("src/main.velo"),
        r#"
import billing::pricing { gross_usd }
import fx_kit as fx

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let total_usd = gross_usd(100.00)
    let total_pen = fx::usd_to_pen(total_usd).unwrap()
    print(total_usd)
    print(total_pen)
    return Ok(())
}
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("tests/pricing_test.velo"),
        r#"
import billing::pricing { gross_usd }
import fx_kit { usd_to_pen }

fn test_cross_package_conversion() -> Unit {
    let total_usd = gross_usd(100.00)
    assert(total_usd == Money::<USD>::new(118.00))
    let total_pen = usd_to_pen(total_usd).unwrap()
    assert(total_pen == Money::<PEN>::new(442.50))
}
"#,
    )
    .unwrap();

    // 3. `velo lock` + `velo lock --check`
    let lock_gen = Command::new(velo_bin())
        .current_dir(&app_dir)
        .arg("lock")
        .output()
        .expect("velo lock");
    assert!(
        lock_gen.status.success(),
        "velo lock failed: {}",
        String::from_utf8_lossy(&lock_gen.stderr)
    );
    assert!(app_dir.join("velo.lock").is_file());

    let lock_chk = Command::new(velo_bin())
        .current_dir(&app_dir)
        .args(["lock", "--check"])
        .output()
        .expect("velo lock --check");
    assert!(lock_chk.status.success());

    // 4. `velo run` (WASM) vs `velo run --target native` (LLVM) parity on multi-package project!
    let run_wasm = Command::new(velo_bin())
        .current_dir(&app_dir)
        .arg("run")
        .output()
        .expect("velo run wasm");
    assert!(
        run_wasm.status.success(),
        "wasm run failed: {}",
        String::from_utf8_lossy(&run_wasm.stderr)
    );

    let run_native = Command::new(velo_bin())
        .current_dir(&app_dir)
        .args(["run", "--target", "native"])
        .output()
        .expect("velo run native");
    assert!(
        run_native.status.success(),
        "native run failed: {}",
        String::from_utf8_lossy(&run_native.stderr)
    );
    assert_eq!(run_wasm.stdout, run_native.stdout);
    assert_eq!(
        String::from_utf8_lossy(&run_wasm.stdout),
        "118.00\n442.50\n"
    );

    // 5. `velo test` executes multi-file test suite importing local modules & path dep!
    let run_tests = Command::new(velo_bin())
        .current_dir(&app_dir)
        .arg("test")
        .output()
        .expect("velo test");
    assert!(
        run_tests.status.success(),
        "velo test failed: {}",
        String::from_utf8_lossy(&run_tests.stderr)
    );
    assert!(String::from_utf8_lossy(&run_tests.stdout).contains("1 passed; 0 failed"));

    // 6. Tamper with `fx_kit` and confirm `velo lock --check` catches SHA-256 mismatch!
    fs::write(
        fx_dir.join("src/lib.velo"),
        "pub fn usd_to_pen(usd: Money<USD>) -> Result<Money<PEN>, DecimalError> { return usd.convert(Rate::<USD, PEN>::new(9.99), 2, RoundingMode::HALF_EVEN) }\n",
    )
    .unwrap();
    let lock_tampered = Command::new(velo_bin())
        .current_dir(&app_dir)
        .args(["lock", "--check"])
        .output()
        .expect("velo lock --check tampered");
    assert!(!lock_tampered.status.success());
    assert!(String::from_utf8_lossy(&lock_tampered.stderr).contains("integrity mismatch"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn at_16c_rejects_missing_module_cyclic_import_private_symbols_and_cross_module_effects() {
    // 1. Missing module -> E0204
    let r_miss = check_source(
        "miss.velo",
        "import ghost::missing { x }\nfn main() -> Unit {}\n",
        CompileOptions::default(),
    );
    assert!(r_miss.diagnostics.items().iter().any(|d| d.code == "E0204"));

    // 2. Importing private symbol from std::finance -> E0206
    let r_priv_sel = check_source(
        "priv_sel.velo",
        "import std::finance { one_plus }\nfn main() -> Unit { let _ = one_plus(0.1) }\n",
        CompileOptions::default(),
    );
    assert!(r_priv_sel.diagnostics.items().iter().any(|d| d.code == "E0206"));

    // 3. Qualified access to private symbol -> E0206
    let r_priv_qual = check_source(
        "priv_qual.velo",
        "import std::finance as fin\nfn main() -> Unit { let _ = fin::one_plus(0.1) }\n",
        CompileOptions::default(),
    );
    assert!(r_priv_qual.diagnostics.items().iter().any(|d| d.code == "E0206"));

    // 4. Cyclic module imports (a -> b -> a) -> E0205, AND cross-module Default-Deny effect violation -> E0501
    let tmp = std::env::temp_dir().join(format!("velo_at16c_neg_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    fs::write(tmp.join("a.velo"), "import b { fb }\npub fn fa() -> Int64 { return fb() }\n").unwrap();
    fs::write(tmp.join("b.velo"), "import a { fa }\npub fn fb() -> Int64 { return fa() }\n").unwrap();
    fs::write(tmp.join("cycle_main.velo"), "import a { fa }\nfn main() -> Unit { let _ = fa() }\n").unwrap();
    let r_cyc = check_file(&tmp.join("cycle_main.velo"), CompileOptions::default()).unwrap();
    assert!(r_cyc.diagnostics.items().iter().any(|d| d.code == "E0205"));

    fs::write(
        tmp.join("logger.velo"),
        "pub fn emit_log(msg: String) -> Unit effects [io.stdout] { print(msg) }\n",
    )
    .unwrap();
    fs::write(
        tmp.join("pure_main.velo"),
        "import logger { emit_log }\nfn main() -> Unit { emit_log(\"blocked\") }\n",
    )
    .unwrap();
    let r_eff = check_file(&tmp.join("pure_main.velo"), CompileOptions::default()).unwrap();
    assert!(r_eff.diagnostics.items().iter().any(|d| d.code == "E0501"));

    let _ = fs::remove_dir_all(&tmp);
}
