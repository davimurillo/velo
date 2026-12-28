//! Shared test harness utilities for VELO acceptance test suites.

use std::fs;
use std::path::PathBuf;
use std::process::Output;
use std::sync::atomic::{AtomicU64, Ordering};
use velo_driver::{CompileOptions, compile_source_to_wasm, run_wasm_sandboxed};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Compiles `source` to WASM and executes it inside Wasmtime's Default-Deny sandbox.
pub fn compile_and_run(name: &str, source: &str, options: CompileOptions) -> Output {
    let compiled = compile_source_to_wasm(name, source, options);
    assert!(
        compiled.succeeded(),
        "compilation failed for `{name}`:\n{}",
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
    let out = run_wasm_sandboxed(&path).expect("wasmtime execution");
    let _ = fs::remove_file(&path);
    out
}
