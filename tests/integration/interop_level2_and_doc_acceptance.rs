//! Acceptance Tests AT-23 (VELO-SPEC-019, M16):
//! Level-2 Universal Interoperability (`VeloDecimal` 128-bit & `#[repr(C)]` flat structs across
//! `extern "C"`, `--emit-c-header` with live C99 `-Wall -Wextra -Werror`, `--emit-web-bindings`
//! with live Node.js v24 `BigInt` exact decimal + struct marshaling), `velo doc`, and `E0602` guards.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use velo_driver::{CompileOptions, check_source, find_clang, find_native_runtime_lib};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn velo_bin() -> PathBuf {
    let root = repo_root();
    let dbg = root.join("target/debug/velo");
    if dbg.is_file() {
        return dbg;
    }
    let rel = root.join("target/release/velo");
    if rel.is_file() {
        return rel;
    }
    panic!("velo CLI binary not found; run `cargo build --bin velo` first");
}

fn find_node() -> Option<String> {
    let mut candidates = vec!["node".to_string(), "/opt/homebrew/bin/node".to_string()];
    if let Ok(home) = std::env::var("HOME") {
        let nvm_versions = PathBuf::from(home).join(".nvm/versions/node");
        if let Ok(entries) = fs::read_dir(nvm_versions) {
            let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            dirs.sort();
            dirs.reverse();
            for d in dirs {
                candidates.push(d.join("bin/node").display().to_string());
            }
        }
    }
    candidates.into_iter().find(|c| {
        Command::new(c)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

#[test]
fn at_23a_c99_host_calls_velo_level2_repr_c_struct_and_128bit_decimal() {
    let root = repo_root();
    let clang = find_clang().expect("clang must be available");
    let rt_lib = find_native_runtime_lib().expect("libvelo_rt_ffi.a must be built");

    let tmp_dir = std::env::temp_dir().join(format!("velo_at23a_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let header_path = tmp_dir.join("level2_exports.h");
    let obj_path = tmp_dir.join("level2_exports.o");

    let build_out = Command::new(velo_bin())
        .args([
            "build",
            "--target",
            "native",
            "--emit-c-header",
            header_path.to_str().unwrap(),
            root.join("examples/interop/level2_exports.velo")
                .to_str()
                .unwrap(),
            "-o",
            obj_path.to_str().unwrap(),
        ])
        .output()
        .expect("velo build level2 .o + .h");
    assert!(
        build_out.status.success(),
        "velo build level2 failed: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let header_src = fs::read_to_string(&header_path).unwrap();
    assert!(header_src.contains("#define VELO_ABI_VERSION 0x00000400U"));
    assert!(header_src.contains("typedef struct VeloDecimal {"));
    assert!(header_src.contains("typedef struct InvoiceLine {"));
    assert!(header_src.contains("typedef struct InvoiceTotals {"));
    assert!(header_src.contains(
        "void velo_add_exact_decimal(const VeloDecimal* a, const VeloDecimal* b, VeloDecimal* out);"
    ));
    assert!(header_src.contains(
        "void velo_price_line(const InvoiceLine* line, const VeloDecimal* tax_rate, InvoiceTotals* out);"
    ));

    let c_host = tmp_dir.join("c_level2_host.c");
    let c_bin = tmp_dir.join("c_level2_host_bin");
    fs::write(
        &c_host,
        r#"
#include <assert.h>
#include <stdio.h>
#include "level2_exports.h"

int main(void) {
    /* 1. Exact 0.1 + 0.2 == 0.3 across C99 <-> VELO 128-bit Decimal */
    VeloDecimal a = velo_dec_from_parts(1, 0, 1, 0);
    VeloDecimal b = velo_dec_from_parts(2, 0, 1, 0);
    VeloDecimal sum;
    velo_add_exact_decimal(&a, &b, &sum);
    assert(sum.lo == 3 && sum.hi == 0 && sum.scale == 1 && sum.neg == 0);

    /* 2. True >64-bit 128-bit decimal magnitude (hi != 0): (2^64 + 100) * 10^-2 + 0.50 */
    VeloDecimal big_a = velo_dec_from_parts(100, 1, 2, 0);
    VeloDecimal big_b = velo_dec_from_parts(50, 0, 2, 0);
    VeloDecimal big_sum;
    velo_add_exact_decimal(&big_a, &big_b, &big_sum);
    assert(big_sum.lo == 150 && big_sum.hi == 1 && big_sum.scale == 2 && big_sum.neg == 0);

    /* 3. #[repr(C)] InvoiceLine -> InvoiceTotals: 3 * 19.99 = 59.97, 18% tax = 10.79, total = 70.76 */
    InvoiceLine line;
    line.qty = 3;
    line.unit_price = velo_dec_from_parts(1999, 0, 2, 0);
    line.taxable = 1;
    VeloDecimal tax_rate = velo_dec_from_parts(18, 0, 2, 0);
    InvoiceTotals totals;
    velo_price_line(&line, &tax_rate, &totals);

    assert(totals.subtotal.lo == 5997 && totals.subtotal.hi == 0 && totals.subtotal.scale == 2);
    assert(totals.tax.lo == 1079 && totals.tax.hi == 0 && totals.tax.scale == 2);
    assert(totals.grand_total.lo == 7076 && totals.grand_total.hi == 0 && totals.grand_total.scale == 2);

    printf("C99_LEVEL2_OK\n");
    return 0;
}
"#,
    )
    .unwrap();

    let link_out = Command::new(&clang)
        .args([
            "-std=c99",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-I",
            tmp_dir.to_str().unwrap(),
            c_host.to_str().unwrap(),
            obj_path.to_str().unwrap(),
            rt_lib.to_str().unwrap(),
            "-o",
            c_bin.to_str().unwrap(),
        ])
        .output()
        .expect("clang link level2 C99 host");
    assert!(
        link_out.status.success(),
        "clang link failed:\n{}",
        String::from_utf8_lossy(&link_out.stderr)
    );

    let run_out = Command::new(&c_bin).output().expect("run C99 level2 host");
    assert!(run_out.status.success());
    assert_eq!(String::from_utf8_lossy(&run_out.stdout), "C99_LEVEL2_OK\n");

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn at_23b_velo_calls_c99_level2_decimal_and_repr_c_struct() {
    let root = repo_root();
    let out = Command::new(velo_bin())
        .args([
            "run",
            "--target",
            "native",
            "--profile",
            "systems",
            "--link",
            root.join("examples/interop/c_level2_helper.c")
                .to_str()
                .unwrap(),
            root.join("examples/interop/c_level2_calls.velo")
                .to_str()
                .unwrap(),
        ])
        .output()
        .expect("velo run c_level2_calls");
    assert!(
        out.status.success(),
        "c_level2_calls failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "10\n3.80\ntrue\n");
}

#[test]
fn at_23c_nodejs_calls_wasm_level2_decimal_and_repr_c_struct_via_web_bindings() {
    let root = repo_root();
    let Some(node) = find_node() else {
        panic!("node must be available to verify Level-2 --emit-web-bindings");
    };

    let tmp_dir = std::env::temp_dir().join(format!("velo_at23c_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let wasm_path = tmp_dir.join("level2_exports.wasm");
    let build_out = Command::new(velo_bin())
        .args([
            "build",
            "--emit-web-bindings",
            tmp_dir.to_str().unwrap(),
            root.join("examples/interop/level2_exports.velo")
                .to_str()
                .unwrap(),
            "-o",
            wasm_path.to_str().unwrap(),
        ])
        .output()
        .expect("velo build level2 web bindings");
    assert!(
        build_out.status.success(),
        "velo build web bindings failed:\n{}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let mjs_path = tmp_dir.join("level2_exports.mjs");
    let dts_path = tmp_dir.join("level2_exports.d.ts");
    let dts = fs::read_to_string(&dts_path).unwrap();
    assert!(dts.contains("export const VELO_ABI_VERSION: 0x00000400;"));
    assert!(dts.contains("export interface InvoiceLine {"));
    assert!(dts.contains("export interface InvoiceTotals {"));
    assert!(dts.contains("velo_add_exact_decimal(a: string, b: string): string;"));
    assert!(dts.contains("velo_price_line(line: InvoiceLine, tax_rate: string): InvoiceTotals;"));

    let test_js = tmp_dir.join("test_level2_node.mjs");
    fs::write(
        &test_js,
        format!(
            r#"
import assert from 'node:assert/strict';
import fs from 'node:fs';
import {{ instantiateVelo, VELO_ABI_VERSION }} from '{}';

assert.equal(VELO_ABI_VERSION, 0x00000400);
const bytes = fs.readFileSync('{}');
const velo = await instantiateVelo(bytes);

assert.equal(velo.velo_add_exact_decimal('0.1', '0.2'), '0.3');
assert.equal(
  velo.velo_add_exact_decimal('12345678901234567890123456.78', '0.22'),
  '12345678901234567890123457.00'
);

const totals = velo.velo_price_line(
  {{ qty: 3n, unit_price: '19.99', taxable: true }},
  '0.18'
);
assert.deepEqual(totals, {{
  subtotal: '59.97',
  tax: '10.79',
  grand_total: '70.76',
}});

const exempt = velo.velo_price_line(
  {{ qty: 2n, unit_price: '45.50', taxable: false }},
  '0.18'
);
assert.deepEqual(exempt, {{
  subtotal: '91.00',
  tax: '0.00',
  grand_total: '91.00',
}});

console.log('NODE_LEVEL2_OK');
"#,
            mjs_path.display(),
            wasm_path.display()
        ),
    )
    .unwrap();

    let node_out = Command::new(&node)
        .arg(&test_js)
        .output()
        .expect("run node level2 verification");
    assert!(
        node_out.status.success(),
        "node level2 failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&node_out.stdout),
        String::from_utf8_lossy(&node_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&node_out.stdout), "NODE_LEVEL2_OK\n");

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn at_23d_velo_doc_generates_markdown_and_rejects_invalid_repr_c_contracts() {
    let root = repo_root();
    let tmp_md = std::env::temp_dir().join(format!("velo_at23d_doc_{}.md", std::process::id()));
    let _ = fs::remove_file(&tmp_md);

    // 1. `velo doc` on Level-2 FFI library extracts `///` docs, `#[repr(C)]`, fields & `extern "C"`
    let doc_out = Command::new(velo_bin())
        .args([
            "doc",
            root.join("examples/interop/level2_exports.velo")
                .to_str()
                .unwrap(),
            "-o",
            tmp_md.to_str().unwrap(),
        ])
        .output()
        .expect("run velo doc");
    assert!(
        doc_out.status.success(),
        "velo doc failed: {}",
        String::from_utf8_lossy(&doc_out.stderr)
    );
    let md = fs::read_to_string(&tmp_md).unwrap();
    assert!(md.contains("# VELO API Documentation"));
    assert!(md.contains("`pub struct InvoiceLine` `#[repr(C)]`"));
    assert!(md.contains("A single invoice line item laid out with C-compatible ABI fields."));
    assert!(md.contains("`pub extern \"C\" fn velo_price_line(line: InvoiceLine, tax_rate: Decimal) -> InvoiceTotals`"));
    let _ = fs::remove_file(&tmp_md);

    // 2. `velo doc` on directory `standard_library/core` documents std::finance, std::math, std::text
    let std_doc = Command::new(velo_bin())
        .args(["doc", root.join("standard_library/core").to_str().unwrap()])
        .output()
        .expect("run velo doc on stdlib");
    assert!(std_doc.status.success());
    let std_md = String::from_utf8_lossy(&std_doc.stdout);
    assert!(std_md.contains("compute_tax"));
    assert!(std_md.contains("parse_decimal"));
    assert!(std_md.contains("clamp_dec"));

    // 3a. Semantic `#[repr(C)]` contract violations rejected with E0602
    let bad_repr_semantic = r#"
struct Plain { a: Int64 }

#[repr(C)]
struct HasString { s: String }

#[repr(C)]
struct Empty {}

#[repr(C)]
struct HasPlain { p: Plain }

pub extern "C" fn bad_param(p: Plain) -> Int64 {
    return p.a
}

fn main() -> Unit {}
"#;
    let res = check_source(
        "bad_repr_semantic.velo",
        bad_repr_semantic,
        CompileOptions::default(),
    );
    let e0602_sem = res
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0602")
        .count();
    assert!(
        e0602_sem >= 4,
        "expected >=4 semantic E0602 diagnostics for invalid #[repr(C)] contracts, got {e0602_sem}: {:?}",
        res.diagnostics.items()
    );

    // 3b. Generic `#[repr(C)]` struct rejected with E0602 even when uninstantiated
    let bad_repr_generic = r#"
#[repr(C)]
struct Generic<T> { x: T }

fn main() -> Unit {}
"#;
    let gen_res = check_source(
        "bad_repr_generic.velo",
        bad_repr_generic,
        CompileOptions::default(),
    );
    assert!(
        gen_res.diagnostics.items().iter().any(|d| d.code == "E0602"),
        "expected E0602 for generic #[repr(C)] struct, got: {:?}",
        gen_res.diagnostics.items()
    );

    // 3c. Parser-level `#[repr(C)]` misuse (non-struct target / unsupported attr) rejected with E0602
    let bad_repr_parse = r#"
#[repr(C)]
fn not_a_struct() -> Unit {}

#[repr(packed)]
struct Packed { a: Int64 }
"#;
    let parse_res = check_source(
        "bad_repr_parse.velo",
        bad_repr_parse,
        CompileOptions::default(),
    );
    let e0602_parse = parse_res
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0602")
        .count();
    assert!(
        e0602_parse >= 2,
        "expected >=2 parser E0602 diagnostics for invalid #[repr(...)] usage, got {e0602_parse}: {:?}",
        parse_res.diagnostics.items()
    );
}
