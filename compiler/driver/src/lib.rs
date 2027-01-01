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

/// Path of a file shipped in the binary distribution (`<prefix>/bin/velo`, `<prefix>/lib`,
/// `<prefix>/libexec`), or `None` when `velo` runs from a source build (VELO-SPEC-040).
fn find_bundled(rel: &str) -> Option<PathBuf> {
    // Canonicalized so that a symlink to `velo` still finds its own distribution.
    let exe = env::current_exe().ok()?.canonicalize().ok()?;
    let path = exe.parent()?.parent()?.join(rel);
    path.is_file().then_some(path)
}

/// Locates the `wasmtime` runner: the one bundled with the installed toolchain, else the system's.
pub fn find_wasmtime() -> Option<String> {
    let bundled = find_bundled("libexec/wasmtime").map(|p| p.to_string_lossy().into_owned());
    let system = ["wasmtime", "/opt/homebrew/bin/wasmtime", "/usr/local/bin/wasmtime"];
    bundled
        .into_iter()
        .chain(system.map(String::from))
        .find(|candidate| {
            Command::new(candidate)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
        })
}

/// Oldest LLVM `clang` that reads the opaque pointers (`ptr`) of the emitted LLVM IR.
pub const MIN_CLANG_MAJOR: u32 = 15;

/// Whether `clang --version` output belongs to a usable compiler. Apple numbers its releases
/// differently, so only upstream versions are compared.
fn clang_is_supported(version: &str) -> bool {
    let first = version.lines().next().unwrap_or_default();
    if first.contains("Apple") {
        return true;
    }
    first
        .split_once("clang version ")
        .and_then(|(_, v)| v.split('.').next()?.parse::<u32>().ok())
        .is_none_or(|major| major >= MIN_CLANG_MAJOR)
}

/// Locates a supported `clang` LLVM compiler driver. Distributions whose default `clang` is too
/// old ship newer ones as `clang-<major>`.
pub fn find_clang() -> Option<String> {
    ["clang", "/usr/bin/clang", "/opt/homebrew/opt/llvm/bin/clang"]
        .into_iter()
        .map(String::from)
        .chain((MIN_CLANG_MAJOR..=30).rev().map(|v| format!("clang-{v}")))
        .find(|candidate| {
            Command::new(candidate)
                .arg("--version")
                .output()
                .is_ok_and(|o| {
                    o.status.success() && clang_is_supported(&String::from_utf8_lossy(&o.stdout))
                })
        })
}

/// Locates the compiled `libvelo_rt_ffi.a` native static library for LLVM linking.
pub fn find_native_runtime_lib() -> Option<PathBuf> {
    if let Ok(explicit) = env::var("VELO_NATIVE_RT") {
        let p = PathBuf::from(explicit);
        if p.exists() {
            return Some(p);
        }
    }
    // An installed toolchain always links the runtime it was shipped with.
    if let Some(bundled) = find_bundled("lib/libvelo_rt_ffi.a") {
        return Some(bundled);
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        // An optimized `velo` never links the unoptimized runtime built next to it.
        let own = dir.join("libvelo_rt_ffi.a");
        if own.is_file() {
            return Some(own);
        }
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
        .ok_or_else(|| format!("clang {MIN_CLANG_MAJOR} or newer (LLVM backend) not found"))?;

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
        // VELO-SPEC-039 §2.4: on macOS ld64 resolves an undefined symbol from the first library
        // on the command line that defines it. Naming libSystem before the runtime archive makes
        // the 128-bit division builtins (`___divti3`, `___udivti3`, ...) come from libSystem's
        // compiler-rt rather than Rust's `compiler_builtins`, whose divide-by-zero check reaches
        // the precompiled std panic/backtrace machinery (~390 KB, ~0.25 ms of start-up).
        if cfg!(target_os = "macos") {
            cmd.arg("-lSystem").arg("-Wl,-no_warn_duplicate_libraries");
        }
        cmd.arg(&rt_lib).arg("-o").arg(out_path);
        // System libraries the Rust standard library needs; separate from libc before glibc 2.34.
        if cfg!(target_os = "linux") {
            cmd.args(["-lpthread", "-ldl", "-lm"]);
        }
        // Drop unreferenced runtime sections (VELO-SPEC-039): ~1.57 MB -> ~0.47 MB for hello world.
        if cfg!(target_os = "macos") {
            cmd.arg("-Wl,-dead_strip");
        } else if cfg!(target_os = "linux") {
            cmd.arg("-Wl,--gc-sections");
        }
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

/// Explicit Default-Deny runtime capability grants for `velo run` & `velo test` (VELO-SPEC-022, VELO-SPEC-030).
#[derive(Debug, Clone, Default)]
pub struct RunCapabilities {
    /// Allowed host directories (`--allow-fs <dir>` / `--allow-fs=<dir>`).
    pub allow_fs: Vec<PathBuf>,
    /// Optional isolated ephemeral mock FS root mounted as `.` in WASI and `current_dir` in Native (`velo test --mock-fs`).
    pub mock_fs_root: Option<PathBuf>,
    /// Grant access to all host environment variables (`--allow-env`).
    pub allow_env_all: bool,
    /// Grant access to specific host environment variables (`--allow-env=<KEY>`).
    pub allow_env_keys: Vec<String>,
    /// Explicit `KEY=VAL` environment overrides (`--env KEY=VAL`, enables env capability).
    pub env_vars: Vec<(String, String)>,
    /// Grant access to OS/WASI CSPRNG (`--allow-random`).
    pub allow_random: bool,
    /// Grant access to the system clock (`--allow-clock`).
    pub allow_clock: bool,
    /// Optional deterministic SplitMix64 test CSPRNG seed (`velo test --mock-random`). Never exposed in `velo run`.
    pub mock_random_seed: Option<u64>,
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
/// with explicit capability grants (VELO-SPEC-022, VELO-SPEC-030).
pub fn run_wasm_with_caps(wasm_path: &Path, caps: &RunCapabilities) -> Result<Output, String> {
    let wasmtime = find_wasmtime()
        .ok_or_else(|| "wasmtime runner not found; install wasmtime to execute WASM/WASI modules".to_string())?;
    let mut cmd = Command::new(wasmtime);
    cmd.arg("run");
    cmd.arg("--env").arg("__VELO_SANDBOX=1");

    if let Some(mock_root) = &caps.mock_fs_root {
        let mount_src = fs::canonicalize(mock_root).unwrap_or_else(|_| mock_root.clone());
        let s = mount_src.to_string_lossy();
        if !s.is_empty() {
            cmd.arg("--dir").arg(format!("{s}::."));
        }
    }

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

    if let Some(seed) = caps.mock_random_seed {
        cmd.arg("--env").arg("__VELO_ALLOW_RANDOM=1");
        cmd.arg("--env")
            .arg(format!("__VELO_MOCK_RANDOM_SEED={seed}"));
    } else if caps.allow_random {
        cmd.arg("--env").arg("__VELO_ALLOW_RANDOM=1");
    }

    if caps.allow_clock {
        cmd.arg("--env").arg("__VELO_ALLOW_CLOCK=1");
    }

    cmd.arg("--").arg(wasm_path);
    cmd.args(&caps.program_args);

    run_command_with_stdin(cmd, caps.stdin_bytes.as_deref(), "wasmtime")
}

/// Executes a compiled native binary under VELO's Default-Deny capability sandbox
/// mirroring WASI `--allow-fs`, `--allow-env`, `--allow-random`, and `--mock-*` semantics (VELO-SPEC-022, VELO-SPEC-030).
pub fn run_native_with_caps(bin_path: &Path, caps: &RunCapabilities) -> Result<Output, String> {
    let mut cmd = Command::new(bin_path);
    cmd.env_clear();
    cmd.env("__VELO_SANDBOX", "1");

    let mut allowed_fs: Vec<String> = Vec::new();
    if let Some(mock_root) = &caps.mock_fs_root {
        let canon = fs::canonicalize(mock_root).unwrap_or_else(|_| mock_root.clone());
        cmd.current_dir(&canon);
        allowed_fs.push(canon.to_string_lossy().to_string());
    }
    for p in &caps.allow_fs {
        let s = p.to_string_lossy().to_string();
        if !s.is_empty() {
            allowed_fs.push(s);
        }
    }
    if !allowed_fs.is_empty() {
        cmd.env("__VELO_ALLOW_FS", allowed_fs.join("\x1f"));
    }

    if caps.env_granted() {
        cmd.env("__VELO_ALLOW_ENV", "1");
        for (k, v) in caps.collect_allowed_env() {
            cmd.env(k, v);
        }
    }

    if let Some(seed) = caps.mock_random_seed {
        cmd.env("__VELO_ALLOW_RANDOM", "1");
        cmd.env("__VELO_MOCK_RANDOM_SEED", seed.to_string());
    } else if caps.allow_random {
        cmd.env("__VELO_ALLOW_RANDOM", "1");
    }

    if caps.allow_clock {
        cmd.env("__VELO_ALLOW_CLOCK", "1");
    }

    cmd.args(&caps.program_args);

    run_command_with_stdin(cmd, caps.stdin_bytes.as_deref(), "native binary")
}

/// Executes a compiled `.wasm` module inside Wasmtime's Default-Deny WASI sandbox
/// (no filesystem directories mounted, no network sockets, no host env vars).
pub fn run_wasm_sandboxed(wasm_path: &Path) -> Result<Output, String> {
    run_wasm_with_caps(wasm_path, &RunCapabilities::default())
}

/// Configuration for `velo test` v2 (VELO-SPEC-030): deterministic seed, test name filter,
/// and isolated mockable effect capabilities across WASM and LLVM Native.
#[derive(Debug, Clone, Default)]
pub struct TestOptions {
    /// Explicit deterministic seed (`--seed <u64>`). If `None`, a fresh printable seed is generated.
    pub seed: Option<u64>,
    /// Optional substring filter matched against `fn test_*()` names (`--filter <substr>`).
    pub filter: Option<String>,
    /// Enable an isolated per-test ephemeral virtual FS directory (`--mock-fs`).
    pub mock_fs: bool,
    /// Pre-populated relative fixture files `(rel_path, content)` written into each `--mock-fs` sandbox.
    pub mock_fs_files: Vec<(PathBuf, Vec<u8>)>,
    /// Enable deterministic SplitMix64 `std::crypto::random_bytes` seeded from active test seed (`--mock-random`).
    pub mock_random: bool,
    /// Explicit Default-Deny capability grants (`--allow-fs`, `--allow-env`, `--env`, `--allow-random`, `-- args`).
    pub caps: RunCapabilities,
}

static TEST_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Generates a fresh, printable, non-zero 64-bit seed when `--seed` is omitted.
pub fn generate_default_test_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5645_4c4f_2026_0001);
    let seq = TEST_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut z = nanos
        ^ ((std::process::id() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
        ^ seq.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    let out = z ^ (z >> 31);
    if out == 0 { 1 } else { out }
}

/// Validates a relative mock fixture path (rejects absolute paths, empty paths, and `..` traversal).
pub fn validate_mock_fs_rel_path(raw: &str) -> Result<PathBuf, String> {
    if raw.is_empty() || raw.contains('\0') {
        return Err("mock fixture path cannot be empty".to_string());
    }
    let p = Path::new(raw);
    if p.is_absolute() {
        return Err(format!("mock fixture path `{raw}` must be relative"));
    }
    let mut clean = PathBuf::new();
    for comp in p.components() {
        match comp {
            std::path::Component::Normal(seg) => clean.push(seg),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => {
                return Err(format!(
                    "mock fixture path `{raw}` cannot escape sandbox with `..` or root prefix"
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(format!("mock fixture path `{raw}` resolves to empty path"));
    }
    Ok(clean)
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
    pub seed: u64,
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
    run_velo_tests_with_options(file_name, source, options, &TestOptions::default())
}

/// Discovers and runs `fn test_*()` functions in `source` with explicit `velo test` v2 options.
pub fn run_velo_tests_with_options(
    file_name: impl Into<String>,
    source: impl Into<String>,
    options: CompileOptions,
    test_opts: &TestOptions,
) -> TestFileReport {
    run_velo_tests_internal(file_name.into(), source.into(), None, options, test_opts)
}

/// Discovers and runs every `fn test_*()` in an on-disk `.velo` file with multi-file `import` resolution.
pub fn run_velo_tests_file(path: &Path, options: CompileOptions) -> TestFileReport {
    run_velo_tests_file_with_options(path, options, &TestOptions::default())
}

/// Discovers and runs `fn test_*()` functions in an on-disk `.velo` file with explicit `velo test` v2 options.
pub fn run_velo_tests_file_with_options(
    path: &Path,
    options: CompileOptions,
    test_opts: &TestOptions,
) -> TestFileReport {
    let file_str = path.display().to_string();
    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            return TestFileReport {
                file: file_str,
                seed: test_opts.seed.unwrap_or_else(generate_default_test_seed),
                compile_error: Some(format!("cannot read `{}`: {e}", path.display())),
                cases: Vec::new(),
            };
        }
    };
    run_velo_tests_internal(file_str, source, Some(path), options, test_opts)
}

fn prepare_mock_fs_dir(
    seq: u64,
    idx: usize,
    fixtures: &[(PathBuf, Vec<u8>)],
) -> Result<PathBuf, String> {
    let dir = env::temp_dir().join(format!(
        "velo_mock_fs_{}_{}_{}",
        std::process::id(),
        seq,
        idx
    ));
    if dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
    fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create ephemeral mock-fs sandbox: {e}"))?;
    for (rel, bytes) in fixtures {
        let rel_str = rel.to_string_lossy();
        let clean = validate_mock_fs_rel_path(&rel_str)?;
        let dst = dir.join(clean);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create mock-fs subdir `{}`: {e}", parent.display()))?;
        }
        fs::write(&dst, bytes)
            .map_err(|e| format!("failed to write mock-fs fixture `{}`: {e}", rel.display()))?;
    }
    Ok(dir)
}

fn run_velo_tests_internal(
    file_str: String,
    source: String,
    root_file_path: Option<&Path>,
    options: CompileOptions,
    test_opts: &TestOptions,
) -> TestFileReport {
    let explicit_seed = test_opts.seed.is_some();
    let active_seed = test_opts.seed.unwrap_or_else(generate_default_test_seed);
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
            seed: active_seed,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    let program = monomorph::monomorphize_program(program, next_node_id, &mut diags);
    if diags.has_errors() {
        return TestFileReport {
            file: file_str,
            seed: active_seed,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    let resolution = resolve_program(&program, &mut diags);
    let checked = check_program(&program, &resolution, &mut diags);

    if diags.has_errors() {
        return TestFileReport {
            file: file_str,
            seed: active_seed,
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
            seed: active_seed,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    check_ownership(&ir, &mut diags);
    check_effects(&ir, options.profile, &mut diags);
    if diags.has_errors() {
        return TestFileReport {
            file: file_str,
            seed: active_seed,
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
            seed: active_seed,
            compile_error: Some(diags.render_text(&source_map)),
            cases: Vec::new(),
        };
    }

    let test_funcs: Vec<(velo_ir::FuncId, String)> = ir
        .functions
        .iter()
        .filter(|f| f.name.starts_with("test_") && f.params.is_empty())
        .filter(|f| match &test_opts.filter {
            Some(sub) => f.name.contains(sub.as_str()),
            None => true,
        })
        .map(|f| (f.id, f.name.clone()))
        .collect();

    let use_mock_fs = test_opts.mock_fs || !test_opts.mock_fs_files.is_empty();
    let mut cases = Vec::with_capacity(test_funcs.len());
    for (idx, (fid, name)) in test_funcs.into_iter().enumerate() {
        let seq = TEST_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut case_caps = test_opts.caps.clone();
        if explicit_seed || case_caps.env_granted() {
            let has_seed_var = case_caps
                .env_vars
                .iter()
                .any(|(k, _)| k == "VELO_TEST_SEED");
            if !has_seed_var {
                case_caps
                    .env_vars
                    .push(("VELO_TEST_SEED".to_string(), active_seed.to_string()));
            }
        }
        if test_opts.mock_random {
            case_caps.mock_random_seed = Some(active_seed);
        }

        let mock_dir = if use_mock_fs {
            match prepare_mock_fs_dir(seq, idx, &test_opts.mock_fs_files) {
                Ok(dir) => {
                    case_caps.mock_fs_root = Some(dir.clone());
                    Some(dir)
                }
                Err(e) => {
                    cases.push(TestCaseResult {
                        name,
                        passed: false,
                        duration_ms: 0.0,
                        stderr: e,
                    });
                    continue;
                }
            }
        } else {
            None
        };

        let mut test_ir = ir.clone();
        test_ir.entry = Some(fid);
        let t0 = Instant::now();
        let exec = match options.target {
            Target::Wasm32Wasi => match WasmWasiBackend.compile(&test_ir) {
                Ok(bytes) => {
                    let tmp = env::temp_dir().join(format!(
                        "velo_t_{}_{}_{}_{}.wasm",
                        std::process::id(),
                        seq,
                        idx,
                        name
                    ));
                    let res = fs::write(&tmp, bytes)
                        .map_err(|e| format!("write temp wasm failed: {e}"))
                        .and_then(|_| run_wasm_with_caps(&tmp, &case_caps));
                    let _ = fs::remove_file(&tmp);
                    res
                }
                Err(d) => Err(d.message),
            },
            Target::LlvmNative => match LlvmIrBackend.compile(&test_ir) {
                Ok(bytes) => {
                    let ll = String::from_utf8(bytes).unwrap_or_default();
                    let tmp = env::temp_dir().join(format!(
                        "velo_tn_{}_{}_{}_{}",
                        std::process::id(),
                        seq,
                        idx,
                        name
                    ));
                    let res = link_llvm_ir_to_native(&ll, &tmp, options.opt_level)
                        .and_then(|_| run_native_with_caps(&tmp, &case_caps));
                    let _ = fs::remove_file(&tmp);
                    res
                }
                Err(d) => Err(d.message),
            },
        };
        if let Some(dir) = mock_dir {
            let _ = fs::remove_dir_all(&dir);
        }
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
        seed: active_seed,
        compile_error: None,
        cases,
    }
}

#[cfg(test)]
mod clang_version_tests {
    use super::clang_is_supported;

    #[test]
    fn rejects_only_upstream_clang_without_opaque_pointers() {
        assert!(!clang_is_supported("Ubuntu clang version 14.0.0-1ubuntu1.1\n"));
        assert!(clang_is_supported("Ubuntu clang version 15.0.7\n"));
        assert!(clang_is_supported("Debian clang version 19.1.7 (3)\n"));
        assert!(clang_is_supported("Apple clang version 14.0.0 (clang-1400.0.29.202)\n"));
    }
}
