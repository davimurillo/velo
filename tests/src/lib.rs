//! Shared test harness utilities for VELO acceptance test suites (WASM + LLVM Native).

use std::fs;
use std::path::PathBuf;
use std::process::Output;
use std::sync::atomic::{AtomicU64, Ordering};
use velo_driver::{
    CompileOptions, CompileTarget, RunCapabilities, compile_source, compile_source_to_wasm,
    link_llvm_ir_to_native, run_native_with_caps, run_wasm_with_caps,
};

/// Public address of the installer (VELO-SPEC-040): the only place where the documentation may
/// contain the repository owner's username.
const INSTALL_URL: &str = "https://raw.githubusercontent.com/davimurillo/velo/main/install.sh";

/// Removes the exact installer URL from `text` so that username hygiene checks cover the rest.
pub fn without_install_url(text: &str) -> String {
    text.replace(INSTALL_URL, "")
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Compiles `source` to WASM and executes it inside Wasmtime's Default-Deny sandbox.
pub fn compile_and_run(name: &str, source: &str, options: CompileOptions) -> Output {
    compile_and_run_with_caps(name, source, options, &RunCapabilities::default())
}

/// Compiles `source` to WASM and executes it under Wasmtime with explicit `RunCapabilities`.
pub fn compile_and_run_with_caps(
    name: &str,
    source: &str,
    options: CompileOptions,
    caps: &RunCapabilities,
) -> Output {
    let compiled = compile_source_to_wasm(name, source, options);
    assert!(
        compiled.succeeded(),
        "WASM compilation failed for `{name}`:\n{}",
        compiled.diagnostics.render_text(&compiled.source_map)
    );
    let wasm = compiled
        .wasm_bytes
        .expect("successful compilation must produce wasm bytes");

    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path: PathBuf = std::env::temp_dir().join(format!(
        "velo_test_{}_{}_{}.wasm",
        std::process::id(),
        name.replace(['/', '.', ' '], "_"),
        id
    ));
    fs::write(&path, wasm).expect("write temp wasm");
    let out = run_wasm_with_caps(&path, caps).expect("wasmtime execution");
    let _ = fs::remove_file(&path);
    out
}

/// Compiles `source` to a standalone native binary via LLVM IR (`clang`) + `libvelo_rt_ffi.a`
/// and executes it under VELO's Default-Deny sandbox.
pub fn compile_and_run_native(name: &str, source: &str, options: CompileOptions) -> Output {
    compile_and_run_native_with_caps(name, source, options, &RunCapabilities::default())
}

/// Compiles `source` to a standalone native binary and executes it with explicit `RunCapabilities`.
pub fn compile_and_run_native_with_caps(
    name: &str,
    source: &str,
    mut options: CompileOptions,
    caps: &RunCapabilities,
) -> Output {
    options.target = CompileTarget::LlvmNative;
    let compiled = compile_source(name, source, options);
    assert!(
        compiled.succeeded(),
        "LLVM native compilation failed for `{name}`:\n{}",
        compiled.diagnostics.render_text(&compiled.source_map)
    );
    let ll = compiled
        .llvm_ir
        .expect("successful LLVM compilation must produce .ll text");

    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let bin_path: PathBuf = std::env::temp_dir().join(format!(
        "velo_test_native_{}_{}_{}",
        std::process::id(),
        name.replace(['/', '.', ' '], "_"),
        id
    ));
    link_llvm_ir_to_native(&ll, &bin_path, options.opt_level).expect("LLVM native link");
    let out = run_native_with_caps(&bin_path, caps).expect("execute native binary");
    let _ = fs::remove_file(&bin_path);
    out
}

/// Compiles and executes `source` on BOTH `wasm32-wasi` and `native` (LLVM),
/// asserting bit-for-bit identical stdout and identical exit status.
pub fn assert_wasm_and_native_parity(name: &str, source: &str, options: CompileOptions) -> Output {
    assert_wasm_and_native_parity_with_caps(name, source, options, &RunCapabilities::default())
}

/// Compiles and executes `source` on BOTH backends with explicit `RunCapabilities`,
/// asserting bit-for-bit identical stdout, stderr, and exit status.
pub fn assert_wasm_and_native_parity_with_caps(
    name: &str,
    source: &str,
    options: CompileOptions,
    caps: &RunCapabilities,
) -> Output {
    let wasm_out = compile_and_run_with_caps(name, source, options, caps);
    let native_out = compile_and_run_native_with_caps(name, source, options, caps);
    assert_eq!(
        wasm_out.status.code(),
        native_out.status.code(),
        "[{name}] exit status mismatch: wasm={:?} (stderr={}), native={:?} (stderr={})",
        wasm_out.status.code(),
        String::from_utf8_lossy(&wasm_out.stderr),
        native_out.status.code(),
        String::from_utf8_lossy(&native_out.stderr)
    );
    assert_eq!(
        wasm_out.stdout,
        native_out.stdout,
        "[{name}] stdout mismatch between WASM and LLVM Native:\nwasm:   {:?}\nnative: {:?}",
        String::from_utf8_lossy(&wasm_out.stdout),
        String::from_utf8_lossy(&native_out.stdout)
    );
    assert_eq!(
        wasm_out.stderr,
        native_out.stderr,
        "[{name}] stderr mismatch between WASM and LLVM Native:\nwasm:   {:?}\nnative: {:?}",
        String::from_utf8_lossy(&wasm_out.stderr),
        String::from_utf8_lossy(&native_out.stderr)
    );
    native_out
}
