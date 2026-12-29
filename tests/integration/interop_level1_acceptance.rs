//! Acceptance Tests AT-18 (VELO-SPEC-014, M11):
//! Interoperability Level 1 — `extern "C"`, Strict Boundaries (`E0601`, `E0602`),
//! Default-Deny `ffi.unsafe` gated to `--profile systems` (`E0501`, `E0502`),
//! `--emit-c-header` + native `.o` C host linking, and `--emit-web-bindings` (`.mjs`/`.d.ts`)
//! executed live in Node.js with WebAssembly imports & exports.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use velo_driver::{CompileOptions, Profile, check_source, find_clang, find_native_runtime_lib};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn velo_bin() -> PathBuf {
    repo_root().join("target/debug/velo")
}

fn find_node() -> Option<String> {
    let mut candidates: Vec<String> = vec![
        "node".to_string(),
        "/opt/homebrew/bin/node".to_string(),
        "/usr/local/bin/node".to_string(),
    ];
    if let Ok(home) = std::env::var("HOME") {
        let nvm_dir = PathBuf::from(home).join(".nvm/versions/node");
        if let Ok(entries) = fs::read_dir(nvm_dir) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("bin/node"))
                .filter(|p| p.is_file())
                .collect();
            versions.sort();
            versions.reverse();
            for v in versions {
                candidates.push(v.to_string_lossy().into_owned());
            }
        }
    }
    candidates.into_iter().find(|candidate| {
        Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

#[test]
fn at_18a_velo_calls_real_c_and_enforces_strict_boundaries_and_profiles() {
    let root = repo_root();
    let rt_lib = find_native_runtime_lib().expect("libvelo_rt_ffi.a must be built");

    // 1. Live end-to-end execution: VELO calls real C99 functions linked via `--link`
    let run_out = Command::new(velo_bin())
        .env("VELO_NATIVE_RT", &rt_lib)
        .args([
            "run",
            "--target",
            "native",
            "--profile",
            "systems",
            "--link",
            root.join("examples/interop/c_helper.c").to_str().unwrap(),
            root.join("examples/interop/c_calls.velo").to_str().unwrap(),
        ])
        .output()
        .expect("run c_calls.velo with c_helper.c");
    assert!(
        run_out.status.success(),
        "c_calls.velo failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run_out.stdout), "256.25\ntrue\n");

    // 2. Calling `extern "C"` without declaring `effects [ffi.unsafe]` -> E0501
    let missing_eff = r#"
extern "C" {
    fn c_add(a: Int64, b: Int64) -> Int64
}
fn main() -> Unit {
    let _x = c_add(1, 2)
}
"#;
    let r_e0501 = check_source(
        "missing_ffi_eff.velo",
        missing_eff,
        CompileOptions {
            profile: Profile::Systems,
            ..CompileOptions::default()
        },
    );
    assert!(
        r_e0501.diagnostics.items().iter().any(|d| d.code == "E0501"),
        "expected E0501, got: {:?}",
        r_e0501.diagnostics.items()
    );

    // 3. `effects [ffi.unsafe]` under `--profile easy` and `--profile pro` -> E0502
    let with_eff = r#"
extern "C" {
    fn c_add(a: Int64, b: Int64) -> Int64
}
fn main() -> Unit effects [ffi.unsafe] {
    let _x = c_add(1, 2)
}
"#;
    for prof in [Profile::Easy, Profile::Pro] {
        let r_e0502 = check_source(
            "ffi_wrong_profile.velo",
            with_eff,
            CompileOptions {
                profile: prof,
                ..CompileOptions::default()
            },
        );
        assert!(
            r_e0502.diagnostics.items().iter().any(|d| d.code == "E0502"),
            "expected E0502 for profile {prof:?}, got: {:?}",
            r_e0502.diagnostics.items()
        );
    }

    // 4. Unsupported foreign ABI -> E0601
    let bad_abi = r#"
extern "Pascal" {
    fn foo(x: Int64) -> Int64
}
pub extern "Rust" fn bar(x: Int64) -> Int64 { return x }
"#;
    let r_abi = check_source("bad_abi.velo", bad_abi, CompileOptions::default());
    let e0601_count = r_abi
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0601")
        .count();
    assert_eq!(e0601_count, 2, "expected 2 E0601 diagnostics");

    // 5. Non-FFI-safe types crossing `extern "C"` -> E0602 (String, non-repr(C) struct, Int32, Vec, Result)
    let bad_types = r#"
struct PlainStruct { x: Int64 }
extern "C" {
    fn bad_str(s: String) -> Int64
    fn bad_plain(p: PlainStruct) -> PlainStruct
    fn bad_i32(x: Int32) -> Int64
}
pub extern "C" fn bad_vec(v: Vec<Int64>) -> Result<Int64, Error> {
    return Ok(v.len())
}
"#;
    let r_types = check_source("bad_types.velo", bad_types, CompileOptions::default());
    let e0602_count = r_types
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0602")
        .count();
    assert!(
        e0602_count >= 5,
        "expected >=5 E0602 diagnostics, got {e0602_count}: {:?}",
        r_types.diagnostics.items()
    );
}

#[test]
fn at_18b_c_host_calls_velo_library_via_emitted_c_header_and_object_file() {
    let root = repo_root();
    let clang = find_clang().expect("clang must be available");
    let rt_lib = find_native_runtime_lib().expect("libvelo_rt_ffi.a must be built");

    let tmp_dir = std::env::temp_dir().join(format!("velo_at18b_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let header_path = tmp_dir.join("velo_exports.h");
    let obj_path = tmp_dir.join("velo_exports.o");

    // 1. Compile pure VELO library to native `.o` + C99 header `.h`
    let build_out = Command::new(velo_bin())
        .args([
            "build",
            "--target",
            "native",
            "--emit-c-header",
            header_path.to_str().unwrap(),
            root.join("examples/interop/velo_exports.velo")
                .to_str()
                .unwrap(),
            "-o",
            obj_path.to_str().unwrap(),
        ])
        .output()
        .expect("velo build .o + .h");
    assert!(
        build_out.status.success(),
        "velo build .o failed: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    assert!(header_path.exists());
    assert!(obj_path.exists());

    let header_src = fs::read_to_string(&header_path).unwrap();
    assert!(header_src.contains("#ifndef VELO_VELO_EXPORTS_H"));
    assert!(header_src.contains("#define VELO_ABI_VERSION 0x00000400U"));
    assert!(header_src.contains("typedef int32_t velo_bool_t;"));
    assert!(header_src.contains("extern \"C\" {"));
    assert!(header_src.contains(
        "velo_bool_t velo_verify_exact_tax(int64_t net_cents, int64_t tax_bps, int64_t expected_tax_cents);"
    ));
    assert!(header_src.contains("int64_t velo_net_plus_fee_cents(int64_t subtotal_cents, int64_t fee_cents);"));
    assert!(header_src.contains("void velo_print_exact_amount(int64_t cents);"));

    // 2. Write a real C99 host program `#include "velo_exports.h"` calling VELO!
    let c_host = tmp_dir.join("c_host.c");
    let c_bin = tmp_dir.join("c_host_bin");
    fs::write(
        &c_host,
        r#"
#include <assert.h>
#include <stdio.h>
#include "velo_exports.h"

int main(void) {
    assert(VELO_ABI_VERSION == 0x00000400U);
    /* 100.01 * 18.00% = 18.0018 -> HALF_EVEN 18.00 (1800 cents) */
    assert(velo_verify_exact_tax(10001, 1800, 1800) == 1);
    assert(velo_verify_exact_tax(10001, 1800, 1801) == 0);
    /* 250.00 + 6.25 = 256.25 (25625 cents) */
    int64_t total = velo_net_plus_fee_cents(25000, 625);
    assert(total == 25625);
    velo_print_exact_amount(total);
    printf("C_HOST_OK\n");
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
        .expect("clang link C host with VELO .o");
    assert!(
        link_out.status.success(),
        "C host compile/link failed:\n{}",
        String::from_utf8_lossy(&link_out.stderr)
    );

    let exec = Command::new(&c_bin).output().expect("run C host binary");
    assert!(
        exec.status.success(),
        "C host failed: {}",
        String::from_utf8_lossy(&exec.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&exec.stdout), "256.25\nC_HOST_OK\n");

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn at_18c_web_js_ts_bindings_run_live_in_nodejs_with_wasm_imports_and_exports() {
    let tmp_dir = std::env::temp_dir().join(format!("velo_at18c_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    // VELO module combining `extern "C"` WASM host import (`env`) + `pub extern "C" fn` exports
    let src_path = tmp_dir.join("bridge.velo");
    let wasm_path = tmp_dir.join("bridge.wasm");
    fs::write(
        &src_path,
        r#"
extern "C" {
    fn host_bonus_cents(base: Int64) -> Int64
}

pub extern "C" fn calc_total_cents(net_cents: Int64) -> Int64 effects [ffi.unsafe] {
    let bonus = host_bonus_cents(net_cents)
    let total = net_cents + bonus
    // Verify VELO exact 128-bit base-10 decimal invariant inside WASM
    let dec_net = Decimal::from_i64(net_cents).div_exact(100.0).unwrap()
    let dec_bonus = Decimal::from_i64(bonus).div_exact(100.0).unwrap()
    let dec_total = Decimal::from_i64(total).div_exact(100.0).unwrap()
    assert(dec_net + dec_bonus == dec_total)
    return total
}

pub extern "C" fn log_cents(cents: Int64) -> Unit effects [io.stdout] {
    let d = Decimal::from_i64(cents).div_exact(100.0).unwrap()
    print(d)
}
"#,
    )
    .unwrap();

    let build_out = Command::new(velo_bin())
        .args([
            "build",
            "--profile",
            "systems",
            "--emit-web-bindings",
            tmp_dir.to_str().unwrap(),
            src_path.to_str().unwrap(),
            "-o",
            wasm_path.to_str().unwrap(),
        ])
        .output()
        .expect("velo build with --emit-web-bindings");
    assert!(
        build_out.status.success(),
        "velo build web bindings failed:\n{}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let mjs_path = tmp_dir.join("bridge.mjs");
    let dts_path = tmp_dir.join("bridge.d.ts");
    assert!(mjs_path.exists());
    assert!(dts_path.exists());

    let dts = fs::read_to_string(&dts_path).unwrap();
    assert!(dts.contains("export const VELO_ABI_VERSION: 0x00000400;"));
    assert!(dts.contains("host_bonus_cents(base: bigint): bigint;"));
    assert!(dts.contains("calc_total_cents(net_cents: bigint): bigint;"));
    assert!(dts.contains("log_cents(cents: bigint): void;"));

    // Execute the generated `.mjs` bindings LIVE inside Node.js!
    if let Some(node) = find_node() {
        let runner_path = tmp_dir.join("run_node_test.mjs");
        fs::write(
            &runner_path,
            r#"
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { instantiateVelo, VELO_ABI_VERSION } from './bridge.mjs';

assert.equal(VELO_ABI_VERSION, 0x00000400);
const bytes = fs.readFileSync(new URL('./bridge.wasm', import.meta.url));
const velo = await instantiateVelo(bytes, {
  host_bonus_cents(base) {
    return base / 10n;
  },
});

const total = velo.calc_total_cents(25050n);
assert.equal(total, 27555n);
velo.log_cents(total);
assert.equal(velo.stdout.join(''), '275.55\n');
console.log('NODE_WASM_BINDINGS_OK');
"#,
        )
        .unwrap();

        let node_out = Command::new(node)
            .arg(&runner_path)
            .output()
            .expect("run Node.js WASM binding test");
        assert!(
            node_out.status.success(),
            "Node.js binding test failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&node_out.stdout),
            String::from_utf8_lossy(&node_out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&node_out.stdout).trim(),
            "NODE_WASM_BINDINGS_OK"
        );
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}
