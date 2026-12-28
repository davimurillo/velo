//! Compiler pipeline driver orchestrating all VELO phases.

use std::path::Path;
use std::process::{Command, Output};
use velo_codegen::{CodegenBackend, WasmWasiBackend};
use velo_diagnostics::{Diagnostic, DiagnosticBag, DiagnosticPolicy};
use velo_ir::{IrModule, lower_program, verify_module};
use velo_lexer::lex;
use velo_optimizer::{OptLevel, optimize_module};
use velo_ownership::check_ownership;
use velo_parser::parse;
use velo_resolve::resolve_program;
use velo_semantic::check_program;
use velo_span::{SourceMap, Span};

/// Output format for compiler diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticFormat {
    Text,
    Json,
}

/// Compilation options passed to the driver.
#[derive(Debug, Clone, Copy)]
pub struct CompileOptions {
    pub opt_level: OptLevel,
    pub policy: DiagnosticPolicy,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            opt_level: OptLevel::O1,
            policy: DiagnosticPolicy::default(),
        }
    }
}

/// Outcome of frontend checking or full compilation.
#[derive(Debug)]
pub struct CompilationOutput {
    pub source_map: SourceMap,
    pub diagnostics: DiagnosticBag,
    pub ir: Option<IrModule>,
    pub wasm_bytes: Option<Vec<u8>>,
}

impl CompilationOutput {
    pub fn succeeded(&self) -> bool {
        !self.diagnostics.has_errors()
    }

    pub fn render_diagnostics(&self, format: DiagnosticFormat) -> String {
        match format {
            DiagnosticFormat::Text => self.diagnostics.render_text(&self.source_map),
            DiagnosticFormat::Json => self.diagnostics.render_json(&self.source_map),
        }
    }
}

/// Runs lexical analysis, parsing, name resolution, semantic/type checking, IR verification,
/// and CFG ownership & borrowing verification (`E0402–E0404`).
pub fn check_source(
    file_name: impl Into<String>,
    source: impl Into<String>,
    options: CompileOptions,
) -> CompilationOutput {
    let name_str = file_name.into();
    let mut source_map = SourceMap::new();
    let file_id = source_map.add_file(name_str.clone(), source);
    let src_ref = source_map.get(file_id).unwrap().source.clone();
    let mut diags = DiagnosticBag::new(options.policy);

    let tokens = lex(file_id, &src_ref, &mut diags);
    let program = parse(&tokens, &mut diags);
    let resolution = resolve_program(&program, &mut diags);
    let checked = check_program(&program, &resolution, &mut diags);

    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: None,
            wasm_bytes: None,
        };
    }

    let ir = lower_program(name_str, &program, &resolution, &checked);
    if let Err(errs) = verify_module(&ir) {
        for err in errs {
            diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
        }
    } else {
        check_ownership(&ir, &mut diags);
    }

    CompilationOutput {
        source_map,
        diagnostics: diags,
        ir: Some(ir),
        wasm_bytes: None,
    }
}

/// Compiles VELO source through the entire pipeline into a standalone WebAssembly/WASI binary.
pub fn compile_source_to_wasm(
    file_name: impl Into<String>,
    source: impl Into<String>,
    options: CompileOptions,
) -> CompilationOutput {
    let name_str = file_name.into();
    let mut source_map = SourceMap::new();
    let file_id = source_map.add_file(name_str.clone(), source);
    let src_ref = source_map.get(file_id).unwrap().source.clone();
    let mut diags = DiagnosticBag::new(options.policy);

    let tokens = lex(file_id, &src_ref, &mut diags);
    let program = parse(&tokens, &mut diags);
    let resolution = resolve_program(&program, &mut diags);
    let checked = check_program(&program, &resolution, &mut diags);

    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: None,
            wasm_bytes: None,
        };
    }

    let mut ir = lower_program(name_str, &program, &resolution, &checked);

    // Mandatory IR verification before ownership checking and optimization
    if let Err(errs) = verify_module(&ir) {
        for err in errs {
            diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
        }
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: Some(ir),
            wasm_bytes: None,
        };
    }

    // Mandatory CFG Ownership & Borrowing verification (VELO-SPEC-008, M4)
    check_ownership(&ir, &mut diags);
    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: Some(ir),
            wasm_bytes: None,
        };
    }

    optimize_module(&mut ir, options.opt_level);

    // Re-verify IR invariants after optimization
    if let Err(errs) = verify_module(&ir) {
        for err in errs {
            diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
        }
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: Some(ir),
            wasm_bytes: None,
        };
    }

    let backend = WasmWasiBackend;
    match backend.compile(&ir) {
        Ok(bytes) => CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: Some(ir),
            wasm_bytes: Some(bytes),
        },
        Err(err) => {
            diags.push(err);
            CompilationOutput {
                source_map,
                diagnostics: diags,
                ir: Some(ir),
                wasm_bytes: None,
            }
        }
    }
}

/// Locates the `wasmtime` runner binary on the system.
pub fn find_wasmtime() -> Option<String> {
    for candidate in ["wasmtime", "/opt/homebrew/bin/wasmtime", "/usr/local/bin/wasmtime"] {
        if Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Executes a compiled `.wasm` module inside Wasmtime's Default-Deny WASI sandbox
/// (no filesystem directories mounted, no network sockets, no host env vars).
pub fn run_wasm_sandboxed(wasm_path: &Path) -> Result<Output, String> {
    let wasmtime = find_wasmtime()
        .ok_or_else(|| "wasmtime runner not found; install wasmtime to execute WASM/WASI modules".to_string())?;
    Command::new(wasmtime)
        .arg("run")
        .arg(wasm_path)
        .output()
        .map_err(|e| format!("failed to execute wasmtime: {e}"))
}
