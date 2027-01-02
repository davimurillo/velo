//! Effect and Permission Analyzer enforcing Default Deny (VELO-SPEC-008, M5).
//!
//! Enforces:
//! - `E0501`: Undeclared direct or transitive effect under Default Deny
//! - `E0502`: Low-level hardware/unsafe effects (`sys.unsafe`, `hw.*`) restricted to `--profile systems`

use std::collections::BTreeSet;
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_ir::{InstKind, IrFunction, IrModule, SysOp};
use velo_span::Span;

/// VELO language profiles over the same semantic & IR kernel (VELO-SPEC-008 §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LanguageProfile {
    #[default]
    Easy,
    Pro,
    Systems,
}

impl LanguageProfile {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "easy" => Some(Self::Easy),
            "pro" => Some(Self::Pro),
            "systems" => Some(Self::Systems),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Easy => "easy",
            Self::Pro => "pro",
            Self::Systems => "systems",
        }
    }
}

/// Checks whether a declared effect list covers a required hierarchical effect path.
///
/// For example, `effects [io]` subsumes `io.stdout` and `io.stderr`;
/// `effects [io.stdout]` covers `io.stdout` only.
pub fn effect_covered(declared: &[String], required: &str) -> bool {
    declared.iter().any(|d| {
        d == required
            || required
                .strip_prefix(d.as_str())
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

fn is_systems_only_effect(eff: &str) -> bool {
    eff == "sys.unsafe"
        || eff.starts_with("sys.unsafe.")
        || eff == "ffi.unsafe"
        || eff.starts_with("ffi.unsafe.")
        || eff == "ffi"
        || eff == "hw"
        || eff.starts_with("hw.")
}

/// Verifies Default Deny effect declarations transitively across the call graph
/// and enforces profile-gated low-level capabilities.
pub fn check_effects(module: &IrModule, profile: LanguageProfile, diags: &mut DiagnosticBag) {
    // 1. Validate profile-restricted declared effects (`sys.unsafe`, `hw.*`)
    for func in &module.functions {
        for eff in &func.effects {
            if is_systems_only_effect(eff) && profile != LanguageProfile::Systems {
                let fn_span = first_fn_span(func);
                diags.push(
                    Diagnostic::error(
                        "E0502",
                        format!(
                            "effect `{eff}` in function `{}` requires profile `systems` (active profile: `{}`)",
                            func.name,
                            profile.as_str()
                        ),
                        fn_span,
                    )
                    .with_help("compile with `--profile systems` to enable low-level hardware/unsafe effects"),
                );
            }
        }
    }

    // 2. Compute transitive declared/required effects per function via call-graph fixpoint
    // Direct primitive effects come from IR instructions (e.g., Print* -> `io.stdout`).
    // Transitive effects come from calls to other functions (using their declared + primitive effects).
    let n = module.functions.len();
    let mut fn_declared: Vec<BTreeSet<String>> = module
        .functions
        .iter()
        .map(|f| f.effects.iter().cloned().collect())
        .collect();

    // Check every function body against its OWN declared effects!
    // For calls `f -> g`, `g`'s contract is `g.effects` (plus any primitive effects of `g` if `g` forgot to declare them,
    // though `g` itself will also receive E0501).
    let mut fn_effective: Vec<BTreeSet<String>> = fn_declared.clone();
    for (idx, func) in module.functions.iter().enumerate() {
        for bb in &func.blocks {
            for inst in &bb.instructions {
                if let Some(req) = primitive_effect(&inst.kind) {
                    fn_effective[idx].insert(req.to_string());
                }
            }
        }
    }

    loop {
        let mut changed = false;
        for idx in 0..n {
            let mut extra = Vec::new();
            for bb in &module.functions[idx].blocks {
                for inst in &bb.instructions {
                    if let InstKind::Call { callee, .. } = inst.kind {
                        let ci = callee.0 as usize;
                        if ci < n {
                            for eff in &fn_effective[ci] {
                                if !fn_effective[idx].contains(eff) {
                                    extra.push(eff.clone());
                                }
                            }
                        }
                    }
                }
            }
            if !extra.is_empty() {
                fn_effective[idx].extend(extra);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // 3. Emit E0501 at every instruction/call site requiring an effect not declared by the caller
    let _ = &mut fn_declared;
    for func in &module.functions {
        for bb in &func.blocks {
            for inst in &bb.instructions {
                if let Some(req) = primitive_effect(&inst.kind)
                    && !effect_covered(&func.effects, req)
                {
                    diags.push(
                        Diagnostic::error(
                            "E0501",
                            format!(
                                "undeclared effect `{req}` in function `{}` (Default Deny)",
                                func.name
                            ),
                            inst.span,
                        )
                        .with_help(format!(
                            "declare `effects [{req}]` on function `{}`",
                            func.name
                        )),
                    );
                }

                if let InstKind::Call { callee, .. } = inst.kind {
                    let ci = callee.0 as usize;
                    if ci < n {
                        let callee_fn = &module.functions[ci];
                        // Require caller to cover every declared effect of callee (plus transitive ones)
                        for req in &fn_effective[ci] {
                            if !effect_covered(&func.effects, req) {
                                diags.push(
                                    Diagnostic::error(
                                        "E0501",
                                        format!(
                                            "function `{}` calls `{}` which requires undeclared effect `{req}` (Default Deny)",
                                            func.name, callee_fn.name
                                        ),
                                        inst.span,
                                    )
                                    .with_help(format!(
                                        "declare `effects [{req}]` on function `{}`",
                                        func.name
                                    )),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

fn primitive_effect(kind: &InstKind) -> Option<&'static str> {
    match kind {
        InstKind::PrintStr(_)
        | InstKind::PrintInt(_)
        | InstKind::PrintDec(_)
        | InstKind::PrintBool(_) => Some("io.stdout"),
        InstKind::IoEprintStr(_) => Some("io.stderr"),
        InstKind::IoReadLineBytes => Some("io.stdin"),
        InstKind::FsReadBytes(_) | InstKind::FsExists(_) => Some("fs.read"),
        InstKind::FsWriteBytes { .. } => Some("fs.write"),
        InstKind::Sys { op, .. } => match op {
            SysOp::FsOpenRead | SysOp::FsRead => Some("fs.read"),
            SysOp::FsOpenWrite | SysOp::FsWrite => Some("fs.write"),
            SysOp::IoWrite => Some("io.stdout"),
            // Closing needs a file that was opened with permission; the rest only uses memory.
            _ => None,
        },
        InstKind::EnvArgs | InstKind::EnvVar(_) => Some("env.read"),
        InstKind::ProcessExit(_) => Some("process.exit"),
        InstKind::CryptoRandomBytes(_) => Some("crypto.random"),
        InstKind::ClockNowMs => Some("clock.read"),
        InstKind::UnsafeEffectBarrier => Some("sys.unsafe"),
        InstKind::ExternCall { .. } => Some("ffi.unsafe"),
        InstKind::CancelTokenNew | InstKind::CancelTokenCancel(_) | InstKind::TaskEffectBarrier => {
            Some("concurrency.task")
        }
        _ => None,
    }
}

fn first_fn_span(func: &IrFunction) -> Span {
    func.blocks
        .first()
        .and_then(|bb| bb.instructions.first())
        .map(|i| i.span)
        .unwrap_or(Span::DUMMY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_ir::{lower_program, verify_module};
    use velo_lexer::lex;
    use velo_parser::parse;
    use velo_resolve::resolve_program;
    use velo_semantic::check_program;
    use velo_span::FileId;

    fn run_effects(src: &str, profile: LanguageProfile) -> DiagnosticBag {
        let mut diags = DiagnosticBag::default();
        let tokens = lex(FileId(0), src, &mut diags);
        let prog = parse(&tokens, &mut diags);
        let res = resolve_program(&prog, &mut diags);
        let checked = check_program(&prog, &res, &mut diags);
        assert!(!diags.has_errors(), "frontend errors: {:?}", diags.items());
        let ir = lower_program("test", &prog, &res, &checked);
        assert!(verify_module(&ir).is_ok());
        check_effects(&ir, profile, &mut diags);
        diags
    }

    #[test]
    fn rejects_direct_and_transitive_undeclared_io_effect() {
        let direct = "fn pure_fn() -> Unit {\n    print(\"nope\")\n}\n";
        let d1 = run_effects(direct, LanguageProfile::Easy);
        assert!(d1.items().iter().any(|d| d.code == "E0501"));

        let transitive = r#"
fn log_msg() -> Unit effects [io.stdout] {
    print("hi")
}
fn caller() -> Unit {
    log_msg()
}
"#;
        let d2 = run_effects(transitive, LanguageProfile::Easy);
        assert!(d2.items().iter().any(|d| d.code == "E0501"));
    }

    #[test]
    fn parent_effect_io_subsumes_io_stdout_and_systems_gates_hw() {
        let ok = "fn main() -> Unit effects [io] {\n    print(\"ok\")\n}\n";
        assert!(!run_effects(ok, LanguageProfile::Easy).has_errors());

        let hw = "fn poke() -> Unit effects [hw.mmio] {}\n";
        assert!(
            run_effects(hw, LanguageProfile::Easy)
                .items()
                .iter()
                .any(|d| d.code == "E0502")
        );
        assert!(!run_effects(hw, LanguageProfile::Systems).has_errors());
    }
}
