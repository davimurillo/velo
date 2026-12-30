//! Compiler pipeline driver orchestrating all VELO phases.

pub mod modules;
pub mod monomorph;

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Instant;
use velo_codegen::{CodegenBackend, LlvmIrBackend, Target, WasmWasiBackend};
use velo_diagnostics::{Diagnostic, DiagnosticBag, DiagnosticPolicy};
use velo_effects::{LanguageProfile, check_effects};
use velo_ir::{IrModule, lower_program, verify_module};
use velo_optimizer::{OptLevel, optimize_module};
use velo_ownership::check_ownership;
use velo_resolve::resolve_program;
use velo_semantic::check_program;
use velo_span::{SourceMap, Span};

pub use velo_codegen::Target as CompileTarget;
pub use velo_codegen::{emit_c_header, emit_web_bindings};
pub use velo_effects::LanguageProfile as Profile;

/// Output format for compiler diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticFormat {
    Text,
    Json,
}

/// Compilation options passed to the driver.
#[derive(Debug, Clone, Copy)]
pub struct CompileOptions {
    pub target: Target,
    pub profile: LanguageProfile,
    pub opt_level: OptLevel,
    pub policy: DiagnosticPolicy,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            target: Target::Wasm32Wasi,
            profile: LanguageProfile::Easy,
            opt_level: OptLevel::O1,
            policy: DiagnosticPolicy::default(),
        }
    }
}

impl CompileOptions {
    fn effective_policy(&self) -> DiagnosticPolicy {
        let mut policy = self.policy;
        // VELO PRO enables strict unused-result enforcement by default (VELO-SPEC-008 §4)
        if self.profile == LanguageProfile::Pro {
            policy.deny_unused_result = true;
        }
        policy
    }
}

/// Outcome of frontend checking or full compilation.
#[derive(Debug)]
pub struct CompilationOutput {
    pub source_map: SourceMap,
    pub diagnostics: DiagnosticBag,
    pub ir: Option<IrModule>,
    pub wasm_bytes: Option<Vec<u8>>,
    pub llvm_ir: Option<String>,
}

/// Rich static-analysis snapshot for IDE / Language Server tooling (`velo lsp`, `VELO-SPEC-029`).
/// Runs the real compiler frontend without executing user code and without duplicating passes.
#[derive(Debug)]
pub struct AnalysisSnapshot {
    pub source_map: SourceMap,
    pub diagnostics: DiagnosticBag,
    pub root_program: velo_ast::Program,
    pub linked_program: Option<velo_ast::Program>,
    pub resolution: Option<velo_resolve::Resolution>,
    pub checked: Option<velo_semantic::CheckedProgram>,
}

/// Runs full static analysis on an in-memory buffer while resolving local `import`s
/// relative to `root_file_path` (if provided). Never executes user code.
pub fn analyze_source_with_path(
    file_name: impl Into<String>,
    source: impl Into<String>,
    root_file_path: Option<&Path>,
    options: CompileOptions,
) -> AnalysisSnapshot {
    let name_str = file_name.into();
    let src_str = source.into();

    // Parse standalone root AST first so document outlines and doc comments remain
    // available even when imports or downstream type checks fail.
    let mut root_sm = SourceMap::new();
    let root_fid = root_sm.add_file(name_str.clone(), src_str.clone());
    let mut root_diags = DiagnosticBag::new(options.effective_policy());
    let root_tokens = velo_lexer::lex(root_fid, &src_str, &mut root_diags);
    let (root_program, _) = velo_parser::parse_with_base_id(&root_tokens, 1, &mut root_diags);

    let mut source_map = SourceMap::new();
    let mut diags = DiagnosticBag::new(options.effective_policy());

    let (program, next_node_id) = modules::load_and_link_program(
        &name_str,
        &src_str,
        root_file_path,
        &mut source_map,
        &mut diags,
    );
    if diags.has_errors() {
        return AnalysisSnapshot {
            source_map,
            diagnostics: diags,
            root_program,
            linked_program: None,
            resolution: None,
            checked: None,
        };
    }

    let program = monomorph::monomorphize_program(program, next_node_id, &mut diags);
    if diags.has_errors() {
        return AnalysisSnapshot {
            source_map,
            diagnostics: diags,
            root_program,
            linked_program: Some(program),
            resolution: None,
            checked: None,
        };
    }

    let resolution = resolve_program(&program, &mut diags);
    let checked = check_program(&program, &resolution, &mut diags);

    if !diags.has_errors() {
        let ir = lower_program(name_str, &program, &resolution, &checked);
        if let Err(errs) = verify_module(&ir) {
            for err in errs {
                diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
            }
        } else {
            check_ownership(&ir, &mut diags);
            check_effects(&ir, options.profile, &mut diags);
        }
    }

    AnalysisSnapshot {
        source_map,
        diagnostics: diags,
        root_program,
        linked_program: Some(program),
        resolution: Some(resolution),
        checked: Some(checked),
    }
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

/// Runs full static verification on an in-memory source string (supports `import std::*`).
pub fn check_source(
    file_name: impl Into<String>,
    source: impl Into<String>,
    options: CompileOptions,
) -> CompilationOutput {
    check_source_internal(file_name.into(), source.into(), None, options)
}

/// Runs full static verification on an on-disk `.velo` file with multi-file `import`
/// resolution (`std::*`, local modules, and `velo.toml` path dependencies).
pub fn check_file(path: &Path, options: CompileOptions) -> Result<CompilationOutput, String> {
    let source = fs::read_to_string(path)
        .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    Ok(check_source_internal(
        path.display().to_string(),
        source,
        Some(path),
        options,
    ))
}

fn check_source_internal(
    name_str: String,
    source: String,
    root_file_path: Option<&Path>,
    options: CompileOptions,
) -> CompilationOutput {
    let mut source_map = SourceMap::new();
    let mut diags = DiagnosticBag::new(options.effective_policy());

    let (program, next_node_id) = modules::load_and_link_program(
        &name_str,
        &source,
        root_file_path,
        &mut source_map,
        &mut diags,
    );
    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: None,
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    let program = monomorph::monomorphize_program(program, next_node_id, &mut diags);
    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: None,
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    let resolution = resolve_program(&program, &mut diags);
    let checked = check_program(&program, &resolution, &mut diags);

    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: None,
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    let ir = lower_program(name_str, &program, &resolution, &checked);
    if let Err(errs) = verify_module(&ir) {
        for err in errs {
            diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
        }
    } else {
        check_ownership(&ir, &mut diags);
        check_effects(&ir, options.profile, &mut diags);
    }

    CompilationOutput {
        source_map,
        diagnostics: diags,
        ir: Some(ir),
        wasm_bytes: None,
        llvm_ir: None,
    }
}

/// Compiles VELO in-memory source through the entire verified pipeline (supports `import std::*`).
pub fn compile_source(
    file_name: impl Into<String>,
    source: impl Into<String>,
    options: CompileOptions,
) -> CompilationOutput {
    compile_source_internal(file_name.into(), source.into(), None, options)
}

/// Compiles an on-disk `.velo` entry file with full multi-file `import` linking.
pub fn compile_file(path: &Path, options: CompileOptions) -> Result<CompilationOutput, String> {
    let source = fs::read_to_string(path)
        .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    Ok(compile_source_internal(
        path.display().to_string(),
        source,
        Some(path),
        options,
    ))
}

fn compile_source_internal(
    name_str: String,
    source: String,
    root_file_path: Option<&Path>,
    options: CompileOptions,
) -> CompilationOutput {
    let mut source_map = SourceMap::new();
    let mut diags = DiagnosticBag::new(options.effective_policy());

    let (program, next_node_id) = modules::load_and_link_program(
        &name_str,
        &source,
        root_file_path,
        &mut source_map,
        &mut diags,
    );
    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: None,
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    let program = monomorph::monomorphize_program(program, next_node_id, &mut diags);
    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: None,
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    let resolution = resolve_program(&program, &mut diags);
    let checked = check_program(&program, &resolution, &mut diags);

    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: None,
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    let mut ir = lower_program(name_str, &program, &resolution, &checked);

    if let Err(errs) = verify_module(&ir) {
        for err in errs {
            diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
        }
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: Some(ir),
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    // Mandatory CFG Ownership & Borrowing + Default-Deny Effects checks
    check_ownership(&ir, &mut diags);
    check_effects(&ir, options.profile, &mut diags);
    if diags.has_errors() {
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: Some(ir),
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    optimize_module(&mut ir, options.opt_level);

    if let Err(errs) = verify_module(&ir) {
        for err in errs {
            diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
        }
        return CompilationOutput {
            source_map,
            diagnostics: diags,
            ir: Some(ir),
            wasm_bytes: None,
            llvm_ir: None,
        };
    }

    match options.target {
        Target::Wasm32Wasi => {
            let backend = WasmWasiBackend;
            match backend.compile(&ir) {
                Ok(bytes) => CompilationOutput {
                    source_map,
                    diagnostics: diags,
                    ir: Some(ir),
                    wasm_bytes: Some(bytes),
                    llvm_ir: None,
                },
                Err(err) => {
                    diags.push(err);
                    CompilationOutput {
                        source_map,
                        diagnostics: diags,
                        ir: Some(ir),
                        wasm_bytes: None,
                        llvm_ir: None,
                    }
                }
            }
        }
        Target::LlvmNative => {
            let backend = LlvmIrBackend;
            match backend.compile(&ir) {
                Ok(bytes) => {
                    let ll = String::from_utf8(bytes).unwrap_or_default();
                    CompilationOutput {
                        source_map,
                        diagnostics: diags,
                        ir: Some(ir),
                        wasm_bytes: None,
                        llvm_ir: Some(ll),
                    }
                }
                Err(err) => {
                    diags.push(err);
                    CompilationOutput {
                        source_map,
                        diagnostics: diags,
                        ir: Some(ir),
                        wasm_bytes: None,
                        llvm_ir: None,
                    }
                }
            }
        }
    }
}

/// Backwards-compatible helper compiling directly to WebAssembly/WASI.
pub fn compile_source_to_wasm(
    file_name: impl Into<String>,
    source: impl Into<String>,
    mut options: CompileOptions,
) -> CompilationOutput {
    options.target = Target::Wasm32Wasi;
    compile_source(file_name, source, options)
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

/// Locates the `clang` LLVM compiler driver on the system.
pub fn find_clang() -> Option<String> {
    for candidate in ["clang", "/usr/bin/clang", "/opt/homebrew/opt/llvm/bin/clang"] {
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

/// Locates the compiled `libvelo_rt_ffi.a` native static library for LLVM linking.
pub fn find_native_runtime_lib() -> Option<PathBuf> {
    if let Ok(explicit) = env::var("VELO_NATIVE_RT") {
        let p = PathBuf::from(explicit);
        if p.exists() {
            return Some(p);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("libvelo_rt_ffi.a"));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("release/libvelo_rt_ffi.a"));
            candidates.push(parent.join("debug/libvelo_rt_ffi.a"));
            if let Some(grand) = parent.parent() {
                candidates.push(grand.join("release/libvelo_rt_ffi.a"));
                candidates.push(grand.join("debug/libvelo_rt_ffi.a"));
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.join("target/release/libvelo_rt_ffi.a"));
        candidates.push(cwd.join("target/debug/libvelo_rt_ffi.a"));
        if let Some(parent) = cwd.parent() {
            candidates.push(parent.join("target/release/libvelo_rt_ffi.a"));
            candidates.push(parent.join("target/debug/libvelo_rt_ffi.a"));
        }
    }
    candidates
        .into_iter()
        .filter(|p| p.exists())
        .max_by_key(|p| {
            fs::metadata(p)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
        })
}

/// Compiles emitted LLVM IR (`.ll`) and links statically with `libvelo_rt_ffi.a`
/// into a standalone native executable using `clang`.
pub fn link_llvm_ir_to_native(
    llvm_ir: &str,
    out_bin: &Path,
    opt_level: OptLevel,
) -> Result<(), String> {
    link_llvm_ir_to_native_with_links(llvm_ir, out_bin, opt_level, &[])
}

/// Compiles emitted LLVM IR (`.ll`) into either a relocatable `.o` object file (when `out_path`
/// ends with `.o`) or a standalone native executable linked against `extra_links` (`.c`/`.o`/`.a`)
/// and `libvelo_rt_ffi.a`.
pub fn link_llvm_ir_to_native_with_links(
    llvm_ir: &str,
    out_path: &Path,
    opt_level: OptLevel,
    extra_links: &[PathBuf],
) -> Result<(), String> {
    let clang = find_clang()
        .ok_or_else(|| "clang (LLVM backend) not found on PATH or /usr/bin/clang".to_string())?;

    let tmp_ll = env::temp_dir().join(format!(
        "velo_llvm_{}_{}.ll",
        std::process::id(),
        out_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("out")
    ));
    fs::write(&tmp_ll, llvm_ir).map_err(|e| format!("failed to write temp LLVM IR: {e}"))?;

    let opt_flag = match opt_level {
        OptLevel::O0 => "-O0",
        OptLevel::O1 => "-O2",
    };

    let is_object = out_path.extension().and_then(|e| e.to_str()) == Some("o");
    let mut cmd = Command::new(&clang);
    cmd.arg(opt_flag).arg("-Wno-override-module");
    if is_object {
        cmd.arg("-c").arg(&tmp_ll).arg("-o").arg(out_path);
    } else {
        let rt_lib = find_native_runtime_lib().ok_or_else(|| {
            "native runtime `libvelo_rt_ffi.a` not found; run `cargo build -p velo-rt-ffi` first"
                .to_string()
        })?;
        cmd.arg(&tmp_ll);
        for extra in extra_links {
            cmd.arg(extra);
        }
        cmd.arg(&rt_lib).arg("-o").arg(out_path);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("failed to invoke `{clang}`: {e}"))?;

    let _ = fs::remove_file(&tmp_ll);

    if !output.status.success() {
        return Err(format!(
            "LLVM native link failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

/// Explicit Default-Deny runtime capability grants for `velo run` (VELO-SPEC-022).
#[derive(Debug, Clone, Default)]
pub struct RunCapabilities {
    /// Allowed host directories (`--allow-fs <dir>` / `--allow-fs=<dir>`).
    pub allow_fs: Vec<PathBuf>,
    /// Grant access to all host environment variables (`--allow-env`).
    pub allow_env_all: bool,
    /// Grant access to specific host environment variables (`--allow-env=<KEY>`).
    pub allow_env_keys: Vec<String>,
    /// Explicit `KEY=VAL` environment overrides (`--env KEY=VAL`, enables env capability).
    pub env_vars: Vec<(String, String)>,
    /// Grant access to OS/WASI CSPRNG (`--allow-random`).
    pub allow_random: bool,
    /// User program arguments passed after `--` (`argv[1..]`).
    pub program_args: Vec<String>,
    /// Optional stdin payload piped into the guest process.
    pub stdin_bytes: Option<Vec<u8>>,
}

impl RunCapabilities {
    fn env_granted(&self) -> bool {
        self.allow_env_all || !self.allow_env_keys.is_empty() || !self.env_vars.is_empty()
    }

    fn collect_allowed_env(&self) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        if self.allow_env_all {
            for (k, v) in env::vars() {
                if !k.starts_with("__VELO_") && !k.contains('=') && !k.contains('\0') {
                    pairs.push((k, v));
                }
            }
        } else {
            for k in &self.allow_env_keys {
                if !k.starts_with("__VELO_")
                    && !k.contains('=')
                    && let Ok(v) = env::var(k)
                {
                    pairs.push((k.clone(), v));
                }
            }
        }
        for (k, v) in &self.env_vars {
            if !k.starts_with("__VELO_") && !k.contains('=') && !k.contains('\0') {
                pairs.push((k.clone(), v.clone()));
            }
        }
        pairs
    }
}

fn run_command_with_stdin(mut cmd: Command, stdin_bytes: Option<&[u8]>, label: &str) -> Result<Output, String> {
    if let Some(input) = stdin_bytes {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to execute {label}: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input);
        }
        child
            .wait_with_output()
            .map_err(|e| format!("failed to wait on {label}: {e}"))
    } else {
        cmd.output()
            .map_err(|e| format!("failed to execute {label}: {e}"))
    }
}

/// Executes a compiled `.wasm` module inside Wasmtime's Default-Deny WASI sandbox
/// with explicit capability grants (VELO-SPEC-022).
pub fn run_wasm_with_caps(wasm_path: &Path, caps: &RunCapabilities) -> Result<Output, String> {
    let wasmtime = find_wasmtime()
        .ok_or_else(|| "wasmtime runner not found; install wasmtime to execute WASM/WASI modules".to_string())?;
    let mut cmd = Command::new(wasmtime);
    cmd.arg("run");
    cmd.arg("--env").arg("__VELO_SANDBOX=1");

    for dir in &caps.allow_fs {
        let raw = dir.to_string_lossy().to_string();
        if !raw.is_empty() {
            cmd.arg("--dir").arg(format!("{raw}::{raw}"));
            if let Ok(canon) = fs::canonicalize(dir) {
                let cstr = canon.to_string_lossy().to_string();
                if cstr != raw {
                    cmd.arg("--dir").arg(format!("{cstr}::{cstr}"));
                }
            }
        }
    }

    if caps.env_granted() {
        cmd.arg("--env").arg("__VELO_ALLOW_ENV=1");
        for (k, v) in caps.collect_allowed_env() {
            cmd.arg("--env").arg(format!("{k}={v}"));
        }
    }

    if caps.allow_random {
        cmd.arg("--env").arg("__VELO_ALLOW_RANDOM=1");
    }

    cmd.arg("--").arg(wasm_path);
    cmd.args(&caps.program_args);

    run_command_with_stdin(cmd, caps.stdin_bytes.as_deref(), "wasmtime")
}

/// Executes a compiled native binary under VELO's Default-Deny capability sandbox
/// mirroring WASI `--allow-fs`, `--allow-env`, and `--allow-random` semantics (VELO-SPEC-022).
pub fn run_native_with_caps(bin_path: &Path, caps: &RunCapabilities) -> Result<Output, String> {
    let mut cmd = Command::new(bin_path);
    cmd.env_clear();
    cmd.env("__VELO_SANDBOX", "1");

    if !caps.allow_fs.is_empty() {
        let joined = caps
            .allow_fs
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("\x1f");
        cmd.env("__VELO_ALLOW_FS", joined);
    }

    if caps.env_granted() {
        cmd.env("__VELO_ALLOW_ENV", "1");
        for (k, v) in caps.collect_allowed_env() {
            cmd.env(k, v);
        }
    }

    if caps.allow_random {
        cmd.env("__VELO_ALLOW_RANDOM", "1");
    }

    cmd.args(&caps.program_args);

    run_command_with_stdin(cmd, caps.stdin_bytes.as_deref(), "native binary")
}

/// Executes a compiled `.wasm` module inside Wasmtime's Default-Deny WASI sandbox
/// (no filesystem directories mounted, no network sockets, no host env vars).
pub fn run_wasm_sandboxed(wasm_path: &Path) -> Result<Output, String> {
    run_wasm_with_caps(wasm_path, &RunCapabilities::default())
}

/// Outcome of a single discovered `fn test_*()` case.
#[derive(Debug, Clone)]
pub struct TestCaseResult {
    pub name: String,
    pub passed: bool,
    pub duration_ms: f64,
    pub stderr: String,
}

/// Aggregated result of running all `test_*` functions inside a `.velo` file.
#[derive(Debug)]
pub struct TestFileReport {
    pub file: String,
    pub compile_error: Option<String>,
    pub cases: Vec<TestCaseResult>,
}

impl TestFileReport {
    pub fn passed_count(&self) -> usize {
        self.cases.iter().filter(|c| c.passed).count()
    }

    pub fn failed_count(&self) -> usize {
        self.cases.iter().filter(|c| !c.passed).count()
    }

    pub fn all_passed(&self) -> bool {
        self.compile_error.is_none() && self.failed_count() == 0
    }
}

/// Discovers and runs every zero-argument `fn test_*()` function in `source`
/// using the full verified compiler pipeline (type, ownership, effects, and chosen backend).
pub fn run_velo_tests(
    file_name: impl Into<String>,
    source: impl Into<String>,
    options: CompileOptions,
) -> TestFileReport {
    run_velo_tests_internal(file_name.into(), source.into(), None, options)
}

/// Discovers and runs every `fn test_*()` in an on-disk `.velo` file with multi-file `import` resolution.
pub fn run_velo_tests_file(path: &Path, options: CompileOptions) -> TestFileReport {
    let file_str = path.display().to_string();
    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            return TestFileReport {
                file: file_str,
                compile_error: Some(format!("cannot read `{}`: {e}", path.display())),
                cases: Vec::new(),
            };
        }
    };
    run_velo_tests_internal(file_str, source, Some(path), options)
}

fn run_velo_tests_internal(
    file_str: String,
    source: String,
    root_file_path: Option<&Path>,
    options: CompileOptions,
) -> TestFileReport {
    let mut source_map = SourceMap::new();
    let mut diags = DiagnosticBag::new(options.effective_policy());

    let (program, next_node_id) = modules::load_and_link_program(
        &file_str,
        &source,
        root_file_path,
        &mut source_map,
        &mut diags,
    );
    if diags.has_errors() {
        return TestFileReport {
            file: file_str,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    let program = monomorph::monomorphize_program(program, next_node_id, &mut diags);
    if diags.has_errors() {
        return TestFileReport {
            file: file_str,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    let resolution = resolve_program(&program, &mut diags);
    let checked = check_program(&program, &resolution, &mut diags);

    if diags.has_errors() {
        return TestFileReport {
            file: file_str,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    let mut ir = lower_program(file_str.clone(), &program, &resolution, &checked);
    if let Err(errs) = verify_module(&ir) {
        for err in errs {
            diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
        }
        return TestFileReport {
            file: file_str,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    check_ownership(&ir, &mut diags);
    check_effects(&ir, options.profile, &mut diags);
    if diags.has_errors() {
        return TestFileReport {
            file: file_str,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    optimize_module(&mut ir, options.opt_level);
    if let Err(errs) = verify_module(&ir) {
        for err in errs {
            diags.push(Diagnostic::error("E0901", err.to_string(), Span::DUMMY));
        }
        return TestFileReport {
            file: file_str,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    let test_funcs: Vec<(velo_ir::FuncId, String)> = ir
        .functions
        .iter()
        .filter(|f| f.name.starts_with("test_") && f.params.is_empty())
        .map(|f| (f.id, f.name.clone()))
        .collect();

    let mut cases = Vec::with_capacity(test_funcs.len());
    for (idx, (fid, name)) in test_funcs.into_iter().enumerate() {
        let mut test_ir = ir.clone();
        test_ir.entry = Some(fid);
        let t0 = Instant::now();
        let exec = match options.target {
            Target::Wasm32Wasi => match WasmWasiBackend.compile(&test_ir) {
                Ok(bytes) => {
                    let tmp = env::temp_dir().join(format!(
                        "velo_t_{}_{}_{}.wasm",
                        std::process::id(),
                        idx,
                        name
                    ));
                    let res = fs::write(&tmp, bytes)
                        .map_err(|e| format!("write temp wasm failed: {e}"))
                        .and_then(|_| run_wasm_sandboxed(&tmp));
                    let _ = fs::remove_file(&tmp);
                    res
                }
                Err(d) => Err(d.message),
            },
            Target::LlvmNative => match LlvmIrBackend.compile(&test_ir) {
                Ok(bytes) => {
                    let ll = String::from_utf8(bytes).unwrap_or_default();
                    let tmp = env::temp_dir().join(format!(
                        "velo_tn_{}_{}_{}",
                        std::process::id(),
                        idx,
                        name
                    ));
                    let res = link_llvm_ir_to_native(&ll, &tmp, options.opt_level).and_then(|_| {
                        Command::new(&tmp)
                            .output()
                            .map_err(|e| format!("run native test failed: {e}"))
                    });
                    let _ = fs::remove_file(&tmp);
                    res
                }
                Err(d) => Err(d.message),
            },
        };
        let duration_ms = t0.elapsed().as_secs_f64() * 1000.0;
        match exec {
            Ok(out) => cases.push(TestCaseResult {
                name,
                passed: out.status.success(),
                duration_ms,
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            }),
            Err(e) => cases.push(TestCaseResult {
                name,
                passed: false,
                duration_ms,
                stderr: e,
            }),
        }
    }

    TestFileReport {
        file: file_str,
        compile_error: None,
        cases,
    }
}
