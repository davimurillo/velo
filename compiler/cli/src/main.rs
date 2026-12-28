//! `velo` toolchain CLI entry point (VELO-SPEC-007).

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use velo_diagnostics::DiagnosticPolicy;
use velo_driver::{
    CompileOptions, CompileTarget, DiagnosticFormat, Profile, check_source, compile_source,
    find_clang, find_native_runtime_lib, find_wasmtime, link_llvm_ir_to_native, run_wasm_sandboxed,
};
use velo_optimizer::OptLevel;
use velo_rt_abi::{VELO_ABI_MAJOR, VELO_ABI_MINOR, VELO_ABI_PATCH, VELO_ABI_VERSION};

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
        "check" => cmd_check(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "run" => cmd_run(&args[1..]),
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
         \tcheck <file.velo>   Type-check, ownership-check, and verify Default-Deny effects\n\
         \tbuild <file.velo>   Compile to WebAssembly/WASI (.wasm) or native binary (--target native)\n\
         \trun   <file.velo>   Compile and execute (WASI sandbox by default, or --target native)\n\
         \tdoctor              Inspect toolchain, ABI, backends, and active verifiers\n\
         \n\
         OPTIONS:\n\
         \t-o <path>                    Output path for `build`\n\
         \t--target <wasm32-wasi|native> Backend target (default: wasm32-wasi)\n\
         \t--profile <easy|pro|systems> Language profile (default: easy)\n\
         \t--emit-ir                    Print verified VELO IR to stdout\n\
         \t--emit-llvm                  Print generated LLVM IR (.ll) to stdout\n\
         \t--opt-level <0|1>            Optimization level (default: 1)\n\
         \t--deny unused-result         Elevate W0101 unused Result warnings to errors\n\
         \t--deny warnings              Elevate all warnings to errors\n\
         \t--format <text|json>         Diagnostic output format (default: text)"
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

struct ParsedArgs {
    file: PathBuf,
    output: Option<PathBuf>,
    emit_ir: bool,
    emit_llvm: bool,
    format: DiagnosticFormat,
    options: CompileOptions,
}

fn parse_compile_args(args: &[String]) -> Result<ParsedArgs, String> {
    let mut file: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut emit_ir = false;
    let mut emit_llvm = false;
    let mut format = DiagnosticFormat::Text;
    let mut options = CompileOptions::default();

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
                    _ => return Err(format!("unknown target `{tgt}` (use `wasm32-wasi` or `native`)")),
                };
            }
            "--profile" => {
                i += 1;
                let prof = args.get(i).ok_or("missing value after `--profile`")?;
                options.profile = Profile::parse(prof)
                    .ok_or_else(|| format!("unknown profile `{prof}` (use `easy`, `pro`, or `systems`)"))?;
            }
            "--emit-ir" => {
                emit_ir = true;
            }
            "--emit-llvm" => {
                emit_llvm = true;
                options.target = CompileTarget::LlvmNative;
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
                    return Err(format!("unexpected extra input file `{arg}`"));
                }
                file = Some(PathBuf::from(arg));
            }
        }
        i += 1;
    }

    let file = file.ok_or("missing input `.velo` source file")?;
    Ok(ParsedArgs {
        file,
        output,
        emit_ir,
        emit_llvm,
        format,
        options,
    })
}

fn cmd_check(args: &[String]) -> ExitCode {
    let parsed = match parse_compile_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let source = match fs::read_to_string(&parsed.file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read `{}`: {e}", parsed.file.display());
            return ExitCode::from(1);
        }
    };

    let result = check_source(parsed.file.display().to_string(), source, parsed.options);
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
    let source = match fs::read_to_string(&parsed.file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read `{}`: {e}", parsed.file.display());
            return ExitCode::from(1);
        }
    };

    let result = compile_source(parsed.file.display().to_string(), source, parsed.options);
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
                let mut p = parsed.file.clone();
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
                let mut p = parsed.file.clone();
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
    let source = match fs::read_to_string(&parsed.file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read `{}`: {e}", parsed.file.display());
            return ExitCode::from(1);
        }
    };

    let result = compile_source(parsed.file.display().to_string(), source, parsed.options);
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
