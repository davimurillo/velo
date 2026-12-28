//! `velo` toolchain CLI entry point (VELO-SPEC-007, VELO-SPEC-009).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use velo_diagnostics::DiagnosticPolicy;
use velo_driver::{
    CompileOptions, CompileTarget, DiagnosticFormat, Profile, check_file, compile_file, find_clang,
    find_native_runtime_lib, find_wasmtime, link_llvm_ir_to_native, run_velo_tests_file,
    run_wasm_sandboxed,
};
use velo_fmt::format_source;
use velo_optimizer::OptLevel;
use velo_rt_abi::{VELO_ABI_MAJOR, VELO_ABI_MINOR, VELO_ABI_PATCH, VELO_ABI_VERSION};
use velo_vpm::{VeloLockfile, VeloManifest, init_existing_dir, scaffold_new_project};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return ExitCode::SUCCESS;
    }

    match args[0].as_str() {
        "--version" | "-V" => {
            println!(
                "velo 0.1.0 (ABI v{VELO_ABI_MAJOR}.{VELO_ABI_MINOR}.{VELO_ABI_PATCH} / 0x{VELO_ABI_VERSION:08x})"
            );
            ExitCode::SUCCESS
        }
        "--help" | "-h" | "help" => {
            print_usage();
            ExitCode::SUCCESS
        }
        "doctor" => cmd_doctor(),
        "new" => cmd_new(&args[1..]),
        "init" => cmd_init(&args[1..]),
        "check" => cmd_check(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "run" => cmd_run(&args[1..]),
        "test" => cmd_test(&args[1..]),
        "fmt" => cmd_fmt(&args[1..]),
        "lock" => cmd_lock(&args[1..]),
        other => {
            eprintln!("error: unknown subcommand `{other}`");
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn print_usage() {
    println!(
        "VELO Universal Programming Language Toolchain (v0.1.0)\n\
         \n\
         USAGE:\n\
         \tvelo <COMMAND> [OPTIONS]\n\
         \n\
         COMMANDS:\n\
         \tnew   <name>        Create a new VELO project with velo.toml, src/, and tests/\n\
         \tinit  [name]        Initialize a VELO project in the current directory\n\
         \tcheck [file.velo]   Type-check, ownership-check, and verify Default-Deny effects\n\
         \tbuild [file.velo]   Compile to WebAssembly/WASI (.wasm) or native binary (--target native)\n\
         \trun   [file.velo]   Compile and execute (WASI sandbox by default, or --target native)\n\
         \ttest  [path]        Discover and execute `fn test_*()` suites\n\
         \tfmt   <path>        Format `.velo` files canonically (use `--check` for CI)\n\
         \tlock  [--check]     Generate or verify deterministic `velo.lock` (SHA-256)\n\
         \tdoctor              Inspect toolchain, ABI, backends, and active verifiers\n\
         \n\
         OPTIONS:\n\
         \t-o <path>                    Output path for `build`\n\
         \t--target <wasm32-wasi|native> Backend target (default: wasm32-wasi or velo.toml)\n\
         \t--profile <easy|pro|systems> Language profile (default: easy or velo.toml)\n\
         \t--emit-ir                    Print verified VELO IR to stdout\n\
         \t--emit-llvm                  Print generated LLVM IR (.ll) to stdout\n\
         \t--opt-level <0|1>            Optimization level (default: 1)\n\
         \t--deny unused-result         Elevate W0101 unused Result warnings to errors\n\
         \t--deny warnings              Elevate all warnings to errors\n\
         \t--format <text|json>         Diagnostic output format (default: text)\n\
         \t--check                      Check formatting without writing (`fmt`)"
    );
}

fn cmd_doctor() -> ExitCode {
    println!("VELO Toolchain Doctor");
    println!("  compiler:        velo 0.1.0");
    println!(
        "  runtime ABI:     v{VELO_ABI_MAJOR}.{VELO_ABI_MINOR}.{VELO_ABI_PATCH} (0x{VELO_ABI_VERSION:08x})"
    );
    println!("  decimal engine:  native 128-bit base-10 exact (38 digits, 6 rounding modes, zero f64)");
    println!("  active backends: wasm32-wasi (Default-Deny WASI sandbox), native (LLVM IR -> machine code)");
    println!("  active profiles: easy, pro, systems");
    println!("  active tools:    check, build, run, test, fmt, new, init, vpm (velo.toml + SHA-256)");
    println!("  active checks:   lexer, parser, resolve, types, decimal-exact, mutability, result-must-use, ir-verifier, ownership-cfg, effects-default-deny");

    let mut ok = true;
    match find_wasmtime() {
        Some(bin) => {
            let ver = Command::new(&bin)
                .arg("--version")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|| "available".to_string());
            println!("  wasi runner:     OK ({bin} -> {ver})");
        }
        None => {
            println!("  wasi runner:     MISSING (install `wasmtime`)");
            ok = false;
        }
    }

    match (find_clang(), find_native_runtime_lib()) {
        (Some(clang), Some(rt)) => {
            println!("  llvm native:     OK ({clang} + {})", rt.display());
        }
        (Some(clang), None) => {
            println!("  llvm native:     PARTIAL ({clang} found; run `cargo build -p velo-rt-ffi`)");
        }
        _ => {
            println!("  llvm native:     MISSING (`clang` not found)");
        }
    }

    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn cmd_new(args: &[String]) -> ExitCode {
    let Some(name) = args.first() else {
        eprintln!("error: expected project name (`velo new <name>`)");
        return ExitCode::from(2);
    };
    let dest = PathBuf::from(name);
    match scaffold_new_project(&dest, name) {
        Ok(dir) => {
            println!("created VELO project `{name}` at {}", dir.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_init(args: &[String]) -> ExitCode {
    let cwd = match env::current_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("error: cannot determine current directory: {e}");
            return ExitCode::from(1);
        }
    };
    let name = args.first().cloned().unwrap_or_else(|| {
        cwd.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("velo_app")
            .to_ascii_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-', "_")
    });
    match init_existing_dir(&cwd, &name) {
        Ok(manifest) => {
            println!(
                "initialized VELO project `{}` v{} (sha256: {})",
                manifest.name,
                manifest.version,
                manifest.manifest_sha256()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn load_cwd_manifest() -> Option<VeloManifest> {
    let path = Path::new("velo.toml");
    if path.exists() {
        VeloManifest::from_file(path).ok()
    } else {
        None
    }
}

struct ParsedArgs {
    file: Option<PathBuf>,
    output: Option<PathBuf>,
    emit_ir: bool,
    emit_llvm: bool,
    check_only: bool,
    format: DiagnosticFormat,
    options: CompileOptions,
}

fn parse_compile_args(args: &[String]) -> Result<ParsedArgs, String> {
    let manifest = load_cwd_manifest();
    let mut options = CompileOptions::default();

    // Seed defaults from `velo.toml` if present in CWD; explicit CLI flags override them
    if let Some(m) = &manifest {
        if let Some(p) = Profile::parse(&m.profile) {
            options.profile = p;
        }
        options.target = match m.target.as_str() {
            "native" => CompileTarget::LlvmNative,
            _ => CompileTarget::Wasm32Wasi,
        };
        options.policy.deny_unused_result = m.deny_unused_result;
        options.policy.deny_warnings = m.deny_warnings;
    }

    let mut file: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut emit_ir = false;
    let mut emit_llvm = false;
    let mut check_only = false;
    let mut format = DiagnosticFormat::Text;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" => {
                i += 1;
                let path = args.get(i).ok_or("missing path after `-o`")?;
                output = Some(PathBuf::from(path));
            }
            "--target" => {
                i += 1;
                let tgt = args.get(i).ok_or("missing value after `--target`")?;
                options.target = match tgt.as_str() {
                    "wasm32-wasi" | "wasm" => CompileTarget::Wasm32Wasi,
                    "native" | "llvm" => CompileTarget::LlvmNative,
                    _ => {
                        return Err(format!(
                            "unknown target `{tgt}` (use `wasm32-wasi` or `native`)"
                        ));
                    }
                };
            }
            "--profile" => {
                i += 1;
                let prof = args.get(i).ok_or("missing value after `--profile`")?;
                options.profile = Profile::parse(prof).ok_or_else(|| {
                    format!("unknown profile `{prof}` (use `easy`, `pro`, or `systems`)")
                })?;
            }
            "--emit-ir" => {
                emit_ir = true;
            }
            "--emit-llvm" => {
                emit_llvm = true;
                options.target = CompileTarget::LlvmNative;
            }
            "--check" => {
                check_only = true;
            }
            "--opt-level" => {
                i += 1;
                let lvl = args.get(i).ok_or("missing value after `--opt-level`")?;
                options.opt_level = match lvl.as_str() {
                    "0" => OptLevel::O0,
                    "1" => OptLevel::O1,
                    _ => return Err(format!("unsupported opt-level `{lvl}` (use 0 or 1)")),
                };
            }
            "--deny" => {
                i += 1;
                let lint = args.get(i).ok_or("missing lint name after `--deny`")?;
                match lint.as_str() {
                    "unused-result" => {
                        options.policy = DiagnosticPolicy {
                            deny_unused_result: true,
                            ..options.policy
                        };
                    }
                    "warnings" => {
                        options.policy = DiagnosticPolicy {
                            deny_warnings: true,
                            ..options.policy
                        };
                    }
                    _ => return Err(format!("unknown lint `{lint}`")),
                }
            }
            "--format" => {
                i += 1;
                let fmt = args.get(i).ok_or("missing format after `--format`")?;
                format = match fmt.as_str() {
                    "text" => DiagnosticFormat::Text,
                    "json" => DiagnosticFormat::Json,
                    _ => return Err(format!("unknown format `{fmt}` (use `text` or `json`)")),
                };
            }
            arg if arg.starts_with('-') => {
                return Err(format!("unknown option `{arg}`"));
            }
            arg => {
                if file.is_some() {
                    return Err(format!("unexpected extra input path `{arg}`"));
                }
                file = Some(PathBuf::from(arg));
            }
        }
        i += 1;
    }

    Ok(ParsedArgs {
        file,
        output,
        emit_ir,
        emit_llvm,
        check_only,
        format,
        options,
    })
}

fn resolve_entry_file(parsed: &ParsedArgs) -> Result<PathBuf, String> {
    if let Some(f) = &parsed.file {
        return Ok(f.clone());
    }
    if let Some(m) = load_cwd_manifest() {
        return Ok(PathBuf::from(m.entry));
    }
    Err("missing input `.velo` source file (or run inside a project with `velo.toml`)".to_string())
}

fn cmd_check(args: &[String]) -> ExitCode {
    let parsed = match parse_compile_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let file = match resolve_entry_file(&parsed) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let result = match check_file(&file, parsed.options) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    let rendered = result.render_diagnostics(parsed.format);
    if !rendered.is_empty() && rendered != "[]" {
        eprint!("{rendered}");
    }
    if result.succeeded() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn cmd_build(args: &[String]) -> ExitCode {
    let parsed = match parse_compile_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let file = match resolve_entry_file(&parsed) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let result = match compile_file(&file, parsed.options) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    let rendered = result.render_diagnostics(parsed.format);
    if !rendered.is_empty() && rendered != "[]" {
        eprint!("{rendered}");
    }
    if parsed.emit_ir
        && let Some(ir) = &result.ir
    {
        print!("{ir}");
    }
    if !result.succeeded() {
        return ExitCode::from(1);
    }

    match parsed.options.target {
        CompileTarget::Wasm32Wasi => {
            let Some(bytes) = result.wasm_bytes else {
                return ExitCode::from(1);
            };
            let out_path = parsed.output.unwrap_or_else(|| {
                let mut p = file.clone();
                p.set_extension("wasm");
                p
            });
            if let Err(e) = fs::write(&out_path, bytes) {
                eprintln!("error: cannot write `{}`: {e}", out_path.display());
                return ExitCode::from(1);
            }
            println!("built {}", out_path.display());
            ExitCode::SUCCESS
        }
        CompileTarget::LlvmNative => {
            let Some(ll) = result.llvm_ir else {
                return ExitCode::from(1);
            };
            if parsed.emit_llvm {
                print!("{ll}");
            }
            let out_path = parsed.output.unwrap_or_else(|| {
                let mut p = file.clone();
                p.set_extension("");
                p
            });
            if let Err(e) = link_llvm_ir_to_native(&ll, &out_path, parsed.options.opt_level) {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
            println!("built {}", out_path.display());
            ExitCode::SUCCESS
        }
    }
}

fn cmd_run(args: &[String]) -> ExitCode {
    let parsed = match parse_compile_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let file = match resolve_entry_file(&parsed) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let result = match compile_file(&file, parsed.options) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    let rendered = result.render_diagnostics(parsed.format);
    if !rendered.is_empty() && rendered != "[]" {
        eprint!("{rendered}");
    }
    if !result.succeeded() {
        return ExitCode::from(1);
    }

    match parsed.options.target {
        CompileTarget::Wasm32Wasi => {
            let Some(bytes) = result.wasm_bytes else {
                return ExitCode::from(1);
            };
            let tmp_path = env::temp_dir().join(format!("velo_run_{}.wasm", std::process::id()));
            if let Err(e) = fs::write(&tmp_path, bytes) {
                eprintln!("error: cannot write temporary wasm module: {e}");
                return ExitCode::from(1);
            }
            let exec_res = run_wasm_sandboxed(&tmp_path);
            let _ = fs::remove_file(&tmp_path);
            forward_output(exec_res)
        }
        CompileTarget::LlvmNative => {
            let Some(ll) = result.llvm_ir else {
                return ExitCode::from(1);
            };
            let tmp_bin = env::temp_dir().join(format!("velo_run_native_{}", std::process::id()));
            if let Err(e) = link_llvm_ir_to_native(&ll, &tmp_bin, parsed.options.opt_level) {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
            let exec_res = Command::new(&tmp_bin)
                .output()
                .map_err(|e| format!("failed to execute native binary: {e}"));
            let _ = fs::remove_file(&tmp_bin);
            forward_output(exec_res)
        }
    }
}

fn cmd_test(args: &[String]) -> ExitCode {
    let parsed = match parse_compile_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };

    let target_path = parsed.file.unwrap_or_else(|| {
        if Path::new("tests").is_dir() {
            PathBuf::from("tests")
        } else {
            PathBuf::from(".")
        }
    });

    let mut velo_files = Vec::new();
    if let Err(e) = collect_velo_files(&target_path, &mut velo_files) {
        eprintln!("error: {e}");
        return ExitCode::from(1);
    }
    velo_files.sort();

    let mut total_passed = 0usize;
    let mut total_failed = 0usize;
    let mut had_compile_error = false;

    for file in velo_files {
        let report = run_velo_tests_file(&file, parsed.options);
        if let Some(err) = &report.compile_error {
            had_compile_error = true;
            eprintln!("COMPILE FAIL {}:\n{err}", report.file);
            continue;
        }
        if report.cases.is_empty() {
            continue;
        }
        println!("running {} test(s) in {}", report.cases.len(), report.file);
        for case in &report.cases {
            if case.passed {
                println!("  test {} ... ok ({:.2} ms)", case.name, case.duration_ms);
            } else {
                println!("  test {} ... FAILED ({:.2} ms)", case.name, case.duration_ms);
                if !case.stderr.is_empty() {
                    eprintln!("    stderr: {}", case.stderr);
                }
            }
        }
        total_passed += report.passed_count();
        total_failed += report.failed_count();
    }

    println!(
        "\ntest result: {}. {} passed; {} failed",
        if total_failed == 0 && !had_compile_error {
            "ok"
        } else {
            "FAILED"
        },
        total_passed,
        total_failed
    );

    if total_failed == 0 && !had_compile_error {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn cmd_fmt(args: &[String]) -> ExitCode {
    let parsed = match parse_compile_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };

    let target_path = parsed.file.unwrap_or_else(|| PathBuf::from("."));
    let mut files = Vec::new();
    if let Err(e) = collect_velo_files(&target_path, &mut files) {
        eprintln!("error: {e}");
        return ExitCode::from(1);
    }
    files.sort();

    let mut unformatted = 0usize;
    for file in files {
        let src = match fs::read_to_string(&file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: cannot read `{}`: {e}", file.display());
                return ExitCode::from(1);
            }
        };
        let formatted = format_source(&src);
        if formatted != src {
            if parsed.check_only {
                println!("needs formatting: {}", file.display());
                unformatted += 1;
            } else if let Err(e) = fs::write(&file, formatted) {
                eprintln!("error: cannot write `{}`: {e}", file.display());
                return ExitCode::from(1);
            } else {
                println!("formatted {}", file.display());
            }
        }
    }

    if parsed.check_only && unformatted > 0 {
        eprintln!("{unformatted} file(s) need formatting; run `velo fmt`");
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn cmd_lock(args: &[String]) -> ExitCode {
    let check_only = args.iter().any(|a| a == "--check");
    let root = match env::current_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("error: cannot determine current directory: {e}");
            return ExitCode::from(1);
        }
    };
    if check_only {
        match VeloLockfile::verify(&root) {
            Ok(()) => {
                println!("velo.lock verified (SHA-256 integrity OK)");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        }
    } else {
        match VeloLockfile::write_to(&root) {
            Ok(lock) => {
                println!(
                    "wrote velo.lock ({} package(s) locked with SHA-256)",
                    lock.packages.len()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        }
    }
}

fn collect_velo_files(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if path.is_file() {
        if path.extension().and_then(|e| e.to_str()) == Some("velo") {
            out.push(path.to_path_buf());
        }
        return Ok(());
    }
    if !path.is_dir() {
        return Err(format!("path does not exist: `{}`", path.display()));
    }
    let entries = fs::read_dir(path)
        .map_err(|e| format!("cannot read directory `{}`: {e}", path.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let p = entry.path();
        if let Some(name) = p.file_name().and_then(|n| n.to_str())
            && matches!(name, "target" | ".git" | "node_modules")
        {
            continue;
        }
        if p.is_dir() {
            collect_velo_files(&p, out)?;
        } else if p.extension().and_then(|e| e.to_str()) == Some("velo") {
            out.push(p);
        }
    }
    Ok(())
}

fn forward_output(res: Result<std::process::Output, String>) -> ExitCode {
    match res {
        Ok(output) => {
            print!("{}", String::from_utf8_lossy(&output.stdout));
            eprint!("{}", String::from_utf8_lossy(&output.stderr));
            if output.status.success() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(output.status.code().unwrap_or(1) as u8)
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
