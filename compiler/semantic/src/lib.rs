//! Semantic analyzer and strict static type checker for VELO (VELO-SPEC-003, VELO-SPEC-004).
//!
//! Enforces:
//! - Immutability by default (`E0401`)
//! - Zero implicit numeric conversions (`E0302`)
//! - Exact decimal literals and explicit division (`E0305`, `E0307`, `E0308`)
//! - Compile-time currency incompatibility in `Money<C>` (`E0306`)
//! - Mandatory `Result<T, E>` handling (`W0101`, elevatable via `--deny unused-result`)

use std::collections::{HashMap, HashSet};
use velo_ast::*;
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_resolve::{Resolution, SymbolId, SymbolKind};
use velo_rt_decimal::{Decimal, DecimalError, RoundingMode};
use velo_span::Span;
use velo_types::{
    CurrencySym, EnumInfo, EnumVariantInfo, FnSignature, IntType, MethodReceiver, MethodSignature,
    StructInfo, TraitInfo, TraitMethodInfo, Type,
};

/// Output of semantic analysis and type checking, consumed by VELO IR lowering.
#[derive(Debug, Default, Clone)]
pub struct CheckedProgram {
    pub expr_types: HashMap<NodeId, Type>,
    pub symbol_types: HashMap<SymbolId, Type>,
    pub fn_signatures: HashMap<String, FnSignature>,
    /// Foreign functions declared inside `extern "C" { ... }` blocks (VELO-SPEC-014).
    pub extern_fns: HashMap<String, FnSignature>,
    pub structs: HashMap<String, StructInfo>,
    pub struct_order: Vec<String>,
    pub enums: HashMap<String, EnumInfo>,
    pub enum_order: Vec<String>,
    /// Nominal trait declarations (`trait Name { ... }`, VELO-SPEC-015).
    pub traits: HashMap<String, TraitInfo>,
    /// Verified `(target_type_name, trait_name)` implementations (`impl Trait for Type`).
    pub trait_impls: HashSet<(String, String)>,
    pub methods: HashMap<(String, String), MethodSignature>,
    /// Maps a `MethodCall` or associated `Call` `Expr::id` to `(canonical_fn_name, receiver)`.
    pub resolved_methods: HashMap<NodeId, (String, MethodReceiver)>,
    /// Maps a `StructLiteral` `Expr::id` to its resolved nominal struct name (resolves `Self`).
    pub resolved_structs: HashMap<NodeId, String>,
    /// Maps enum variant constructors (`Path`/`Call`) and `PatternKind::Variant` nodes to `(enum_name, variant_idx)`.
    pub resolved_enum_variants: HashMap<NodeId, (String, u32)>,
    /// Resolved `(param_types, return_type)` for every `ExprKind::Closure` node (VELO-SPEC-016).
    pub closure_types: HashMap<NodeId, (Vec<Type>, Type)>,
}

/// Type-checks and semantically validates a parsed and resolved [`Program`].
pub fn check_program(
    program: &Program,
    resolution: &Resolution,
    diags: &mut DiagnosticBag,
) -> CheckedProgram {
    let mut checker = Checker {
        res: resolution,
        diags,
        out: CheckedProgram::default(),
        current_return: Type::Unit,
        current_self: None,
        loop_depth: 0,
        unsafe_depth: 0,
    };
    checker.check(program);
    checker.out
}

struct Checker<'a> {
    res: &'a Resolution,
    diags: &'a mut DiagnosticBag,
    out: CheckedProgram,
    current_return: Type,
    current_self: Option<String>,
    loop_depth: usize,
    unsafe_depth: usize,
}

impl<'a> Checker<'a> {
    fn check(&mut self, program: &Program) {
        // Pass 1a: register all nominal struct & enum names so they can reference each other
        for item in &program.items {
            match item {
                Item::Struct(s) if !self.out.structs.contains_key(&s.name.name) => {
                    self.out.struct_order.push(s.name.name.clone());
                    self.out.structs.insert(
                        s.name.name.clone(),
                        StructInfo {
                            name: s.name.name.clone(),
                            fields: Vec::new(),
                            is_repr_c: s.is_repr_c,
                        },
                    );
                }
                Item::Enum(e) if !self.out.enums.contains_key(&e.name.name) => {
                    self.out.enum_order.push(e.name.name.clone());
                    self.out.enums.insert(
                        e.name.name.clone(),
                        EnumInfo {
                            name: e.name.name.clone(),
                            variants: Vec::new(),
                        },
                    );
                }
                Item::Trait(tr) if !self.out.traits.contains_key(&tr.name.name) => {
                    self.out.traits.insert(
                        tr.name.name.clone(),
                        TraitInfo {
                            name: tr.name.name.clone(),
                            methods: Vec::new(),
                        },
                    );
                }
                _ => {}
            }
        }

        // Pass 1b: resolve struct field types, function signatures, consts, and impl method signatures
        for item in &program.items {
            match item {
                Item::Struct(s) => {
                    let mut seen_fields = HashSet::new();
                    let mut fields = Vec::with_capacity(s.fields.len());
                    for f in &s.fields {
                        if !seen_fields.insert(f.name.name.clone()) {
                            self.diags.push(Diagnostic::error(
                                "E0202",
                                format!("duplicate field `{}` in struct `{}`", f.name.name, s.name.name),
                                f.name.span,
                            ));
                            continue;
                        }
                        let f_ty = self.resolve_type_expr(&f.ty);
                        if contains_ref_type(&f_ty) {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0312",
                                    format!(
                                        "struct `{}` field `{}` cannot store a reference type `{f_ty}` in VELO v0.2",
                                        s.name.name, f.name.name
                                    ),
                                    f.ty.span,
                                )
                                .with_help("store an owned value inside the struct instead of `&T`/`&mut T`"),
                            );
                        }
                        fields.push((f.name.name.clone(), f_ty));
                    }
                    self.out.structs.insert(
                        s.name.name.clone(),
                        StructInfo {
                            name: s.name.name.clone(),
                            fields,
                            is_repr_c: s.is_repr_c,
                        },
                    );
                }
                Item::Enum(e) => {
                    let mut seen_variants = HashSet::new();
                    let mut variants = Vec::with_capacity(e.variants.len());
                    for v in &e.variants {
                        if !seen_variants.insert(v.name.name.clone()) {
                            self.diags.push(Diagnostic::error(
                                "E0202",
                                format!("duplicate variant `{}` in enum `{}`", v.name.name, e.name.name),
                                v.name.span,
                            ));
                            continue;
                        }
                        let mut v_fields = Vec::with_capacity(v.fields.len());
                        for ft in &v.fields {
                            let f_ty = self.resolve_type_expr(ft);
                            if contains_ref_type(&f_ty) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0312",
                                        format!(
                                            "enum `{}` variant `{}` cannot store a reference type `{f_ty}` in VELO v0.2",
                                            e.name.name, v.name.name
                                        ),
                                        ft.span,
                                    )
                                    .with_help("store an owned value inside the enum variant instead of `&T`/`&mut T`"),
                                );
                            }
                            v_fields.push(f_ty);
                        }
                        variants.push(EnumVariantInfo {
                            name: v.name.name.clone(),
                            fields: v_fields,
                        });
                    }
                    self.out.enums.insert(
                        e.name.name.clone(),
                        EnumInfo {
                            name: e.name.name.clone(),
                            variants,
                        },
                    );
                }
                Item::Function(f) => {
                    let params: Vec<Type> = f
                        .params
                        .iter()
                        .map(|p| self.resolve_type_expr(&p.ty))
                        .collect();
                    let return_type = f
                        .return_type
                        .as_ref()
                        .map(|t| self.resolve_type_expr(t))
                        .unwrap_or(Type::Unit);
                    if let Some((abi, abi_span)) = &f.extern_abi {
                        if abi != "C" {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0601",
                                    format!("unsupported foreign ABI `\"{abi}\"` on function `{}` (only `\"C\"` is supported in VELO v0.3)", f.name.name),
                                    *abi_span,
                                )
                                .with_help("use `extern \"C\"` for native/WebAssembly FFI boundaries"),
                            );
                        }
                        if !f.type_params.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0602",
                                format!("`extern \"C\"` function `{}` cannot declare generic type parameters", f.name.name),
                                f.name.span,
                            ));
                        }
                    }
                    let effects = f.effects.iter().map(|e| e.display_path()).collect();
                    self.out.fn_signatures.insert(
                        f.name.name.clone(),
                        FnSignature {
                            name: f.name.name.clone(),
                            params,
                            return_type,
                            effects,
                        },
                    );
                }
                Item::ExternBlock(blk) => {
                    if blk.abi != "C" {
                        self.diags.push(
                            Diagnostic::error(
                                "E0601",
                                format!("unsupported foreign ABI `\"{}\"` in `extern` block (only `\"C\"` is supported in VELO v0.3)", blk.abi),
                                blk.abi_span,
                            )
                            .with_help("use `extern \"C\" { ... }` for native/WebAssembly FFI imports"),
                        );
                    }
                    for ef in &blk.functions {
                        let params: Vec<Type> = ef
                            .params
                            .iter()
                            .map(|p| self.resolve_type_expr(&p.ty))
                            .collect();
                        let return_type = ef
                            .return_type
                            .as_ref()
                            .map(|t| self.resolve_type_expr(t))
                            .unwrap_or(Type::Unit);
                        let sig = FnSignature {
                            name: ef.name.name.clone(),
                            params,
                            return_type,
                            effects: vec!["ffi.unsafe".to_string()],
                        };
                        self.out.extern_fns.insert(ef.name.name.clone(), sig.clone());
                        self.out.fn_signatures.insert(ef.name.name.clone(), sig);
                    }
                }
                Item::Const(c) => {
                    let ty = self.resolve_type_expr(&c.ty);
                    if let Some(&sym_id) = self.res.node_symbols.get(&c.id) {
                        self.out.symbol_types.insert(sym_id, ty);
                    }
                }
                Item::Trait(tr) => {
                    let prev_self = self.current_self.replace("__TRAIT_SELF__".to_string());
                    let mut seen_methods = HashSet::new();
                    let mut methods = Vec::with_capacity(tr.methods.len());
                    for m in &tr.methods {
                        if !seen_methods.insert(m.name.name.clone()) {
                            self.diags.push(Diagnostic::error(
                                "E0202",
                                format!(
                                    "duplicate method `{}` in trait `{}`",
                                    m.name.name, tr.name.name
                                ),
                                m.name.span,
                            ));
                            continue;
                        }
                        let receiver = m
                            .params
                            .first()
                            .map(|p| match p.receiver {
                                ReceiverKind::None => MethodReceiver::Static,
                                ReceiverKind::Value => MethodReceiver::Value,
                                ReceiverKind::Ref => MethodReceiver::Ref,
                                ReceiverKind::RefMut => MethodReceiver::RefMut,
                            })
                            .unwrap_or(MethodReceiver::Static);
                        let params: Vec<Type> = m
                            .params
                            .iter()
                            .map(|p| self.resolve_type_expr(&p.ty))
                            .collect();
                        let return_type = m
                            .return_type
                            .as_ref()
                            .map(|t| self.resolve_type_expr(t))
                            .unwrap_or(Type::Unit);
                        let effects: Vec<String> =
                            m.effects.iter().map(|e| e.display_path()).collect();
                        methods.push(TraitMethodInfo {
                            name: m.name.name.clone(),
                            receiver,
                            params,
                            return_type,
                            effects,
                        });
                    }
                    self.current_self = prev_self;
                    self.out.traits.insert(
                        tr.name.name.clone(),
                        TraitInfo {
                            name: tr.name.name.clone(),
                            methods,
                        },
                    );
                }
                _ => {}
            }
        }

        // Check for infinite-size recursive struct/enum definitions (E0311)
        let struct_names = self.out.struct_order.clone();
        for sname in &struct_names {
            let mut visiting = HashSet::new();
            if self.nominal_has_cycle(sname, &mut visiting) {
                let span = program
                    .items
                    .iter()
                    .find_map(|it| match it {
                        Item::Struct(s) if s.name.name == *sname => Some(s.name.span),
                        _ => None,
                    })
                    .unwrap_or(Span::DUMMY);
                self.diags.push(Diagnostic::error(
                    "E0311",
                    format!("recursive struct `{sname}` has infinite size"),
                    span,
                ));
            }
        }

        // Validate Level-2 C-ABI contracts for `#[repr(C)]` structs and `extern "C"` boundaries (`VELO-SPEC-019`)
        for item in &program.items {
            match item {
                Item::Struct(s) if s.is_repr_c => {
                    if !s.type_params.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0602",
                            format!("`#[repr(C)]` struct `{}` cannot declare generic type parameters", s.name.name),
                            s.name.span,
                        ));
                    }
                    if s.fields.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0602",
                            format!("`#[repr(C)]` struct `{}` must contain at least one field", s.name.name),
                            s.name.span,
                        ));
                    }
                    if let Some(info) = self.out.structs.get(&s.name.name).cloned() {
                        for (f_ast, (fname, f_ty)) in s.fields.iter().zip(info.fields.iter()) {
                            let mut seen = HashSet::new();
                            if !is_c_abi_param_type(f_ty, &self.out.structs, &mut seen) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0602",
                                        format!(
                                            "field `{fname}: {f_ty}` in `#[repr(C)]` struct `{}` is not FFI-safe",
                                            s.name.name
                                        ),
                                        f_ast.ty.span,
                                    )
                                    .with_help(
                                        "`#[repr(C)]` struct fields allow `Int64`, `Float64`, `Bool`, `Decimal`, or another `#[repr(C)]` struct",
                                    ),
                                );
                            }
                        }
                    }
                }
                Item::Function(f) if f.extern_abi.is_some() => {
                    if let Some(sig) = self.out.fn_signatures.get(&f.name.name).cloned() {
                        for (p, p_ty) in f.params.iter().zip(sig.params.iter()) {
                            let mut seen = HashSet::new();
                            if !is_c_abi_param_type(p_ty, &self.out.structs, &mut seen) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0602",
                                        format!(
                                            "type `{p_ty}` is not FFI-safe across an `extern \"C\"` parameter boundary in function `{}`",
                                            f.name.name
                                        ),
                                        p.ty.span,
                                    )
                                    .with_help(
                                        "VELO v0.3 `extern \"C\"` parameters allow `Int64`, `Float64`, `Bool`, `Decimal`, and `#[repr(C)]` structs",
                                    ),
                                );
                            }
                        }
                        let mut seen = HashSet::new();
                        if !is_c_abi_return_type(&sig.return_type, &self.out.structs, &mut seen) {
                            let rspan = f.return_type.as_ref().map(|t| t.span).unwrap_or(f.name.span);
                            self.diags.push(
                                Diagnostic::error(
                                    "E0602",
                                    format!(
                                        "return type `{}` is not FFI-safe across an `extern \"C\"` boundary in function `{}`",
                                        sig.return_type, f.name.name
                                    ),
                                    rspan,
                                )
                                .with_help(
                                    "VELO v0.3 `extern \"C\"` returns allow `Int64`, `Float64`, `Bool`, `Unit`, `Decimal`, and `#[repr(C)]` structs",
                                ),
                            );
                        }
                    }
                }
                Item::ExternBlock(blk) => {
                    for ef in &blk.functions {
                        if let Some(sig) = self.out.extern_fns.get(&ef.name.name).cloned() {
                            for (p, p_ty) in ef.params.iter().zip(sig.params.iter()) {
                                let mut seen = HashSet::new();
                                if !is_c_abi_param_type(p_ty, &self.out.structs, &mut seen) {
                                    self.diags.push(
                                        Diagnostic::error(
                                            "E0602",
                                            format!(
                                                "type `{p_ty}` is not FFI-safe across an `extern \"C\"` parameter boundary in `{}`",
                                                ef.name.name
                                            ),
                                            p.ty.span,
                                        )
                                        .with_help(
                                            "VELO v0.3 `extern \"C\"` parameters allow `Int64`, `Float64`, `Bool`, `Decimal`, and `#[repr(C)]` structs",
                                        ),
                                    );
                                }
                            }
                            let mut seen = HashSet::new();
                            if !is_c_abi_return_type(&sig.return_type, &self.out.structs, &mut seen) {
                                let rspan = ef.return_type.as_ref().map(|t| t.span).unwrap_or(ef.name.span);
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0602",
                                        format!(
                                            "return type `{}` is not FFI-safe across an `extern \"C\"` boundary in `{}`",
                                            sig.return_type, ef.name.name
                                        ),
                                        rspan,
                                    )
                                    .with_help(
                                        "VELO v0.3 `extern \"C\"` returns allow `Int64`, `Float64`, `Bool`, `Unit`, `Decimal`, and `#[repr(C)]` structs",
                                    ),
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let enum_names = self.out.enum_order.clone();
        for ename in &enum_names {
            let mut visiting = HashSet::new();
            if self.nominal_has_cycle(ename, &mut visiting) {
                let span = program
                    .items
                    .iter()
                    .find_map(|it| match it {
                        Item::Enum(e) if e.name.name == *ename => Some(e.name.span),
                        _ => None,
                    })
                    .unwrap_or(Span::DUMMY);
                self.diags.push(Diagnostic::error(
                    "E0311",
                    format!("recursive enum `{ename}` has infinite size"),
                    span,
                ));
            }
        }

        // Pass 1c: register `impl` and `impl Trait for Type` method signatures (VELO-SPEC-010, VELO-SPEC-015)
        for item in &program.items {
            if let Item::Impl(imp) = item {
                let target_name = imp.target.name.clone();
                let target_is_nominal = self.out.structs.contains_key(&target_name)
                    || self.out.enums.contains_key(&target_name);
                let target_is_builtin = builtin_type_from_name(&target_name).is_some();
                if !target_is_nominal && !(imp.trait_name.is_some() && target_is_builtin) {
                    if self.res.node_symbols.contains_key(&imp.id) {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("`impl` target `{target_name}` is not a valid struct, enum, or trait-implementable type"),
                            imp.target.span,
                        ));
                    }
                    continue;
                }

                let trait_info = if let Some(tr_ident) = &imp.trait_name {
                    if let Some(info) = self.out.traits.get(&tr_ident.name).cloned() {
                        if !self
                            .out
                            .trait_impls
                            .insert((target_name.clone(), tr_ident.name.clone()))
                        {
                            self.diags.push(Diagnostic::error(
                                "E0322",
                                format!(
                                    "duplicate implementation of trait `{}` for `{target_name}`",
                                    tr_ident.name
                                ),
                                imp.span,
                            ));
                        }
                        Some((tr_ident.clone(), info))
                    } else {
                        None
                    }
                } else {
                    None
                };

                let target_concrete_ty = self.resolve_self_name(&target_name);
                let prev_self = self.current_self.replace(target_name.clone());
                let mut implemented_names: HashSet<String> = HashSet::new();

                for m in &imp.methods {
                    let receiver = m
                        .params
                        .first()
                        .map(|p| match p.receiver {
                            ReceiverKind::None => MethodReceiver::Static,
                            ReceiverKind::Value => MethodReceiver::Value,
                            ReceiverKind::Ref => MethodReceiver::Ref,
                            ReceiverKind::RefMut => MethodReceiver::RefMut,
                        })
                        .unwrap_or(MethodReceiver::Static);
                    for p in m.params.iter().skip(1) {
                        if p.receiver != ReceiverKind::None {
                            self.diags.push(Diagnostic::error(
                                "E0101",
                                "`self` receiver must be the first parameter of a method",
                                p.span,
                            ));
                        }
                    }
                    let params: Vec<Type> = m
                        .params
                        .iter()
                        .map(|p| self.resolve_type_expr(&p.ty))
                        .collect();
                    let return_type = m
                        .return_type
                        .as_ref()
                        .map(|t| self.resolve_type_expr(t))
                        .unwrap_or(Type::Unit);
                    let effects: Vec<String> =
                        m.effects.iter().map(|e| e.display_path()).collect();
                    implemented_names.insert(m.name.name.clone());

                    // Validate against trait contract if `impl Trait for Type` (VELO-SPEC-015)
                    if let Some((tr_ident, info)) = &trait_info {
                        if let Some(req) = info.methods.iter().find(|rm| rm.name == m.name.name) {
                            if receiver != req.receiver {
                                self.diags.push(Diagnostic::error(
                                    "E0321",
                                    format!(
                                        "method `{}` in `impl {} for {target_name}` has incompatible receiver (expected {:?}, found {:?})",
                                        m.name.name, tr_ident.name, req.receiver, receiver
                                    ),
                                    m.name.span,
                                ));
                            }
                            let expected_params: Vec<Type> = req
                                .params
                                .iter()
                                .map(|pt| substitute_self_type(pt, &target_concrete_ty))
                                .collect();
                            let expected_ret =
                                substitute_self_type(&req.return_type, &target_concrete_ty);
                            if params.len() != expected_params.len() {
                                self.diags.push(Diagnostic::error(
                                    "E0321",
                                    format!(
                                        "method `{}` in `impl {} for {target_name}` expects {} parameter(s), found {}",
                                        m.name.name,
                                        tr_ident.name,
                                        expected_params.len(),
                                        params.len()
                                    ),
                                    m.name.span,
                                ));
                            } else {
                                for (idx, (act, exp)) in
                                    params.iter().zip(expected_params.iter()).enumerate()
                                {
                                    if !act.is_poison() && !exp.is_poison() && act != exp {
                                        self.diags.push(Diagnostic::error(
                                            "E0321",
                                            format!(
                                                "parameter {} of `{}` in `impl {} for {target_name}` has type `{act}`, expected `{exp}`",
                                                idx + 1,
                                                m.name.name,
                                                tr_ident.name
                                            ),
                                            m.params[idx].ty.span,
                                        ));
                                    }
                                }
                            }
                            if !return_type.is_poison()
                                && !expected_ret.is_poison()
                                && return_type != expected_ret
                            {
                                let rspan = m
                                    .return_type
                                    .as_ref()
                                    .map(|t| t.span)
                                    .unwrap_or(m.name.span);
                                self.diags.push(Diagnostic::error(
                                    "E0321",
                                    format!(
                                        "return type of `{}` in `impl {} for {target_name}` is `{return_type}`, expected `{expected_ret}`",
                                        m.name.name, tr_ident.name
                                    ),
                                    rspan,
                                ));
                            }
                            for impl_eff in &effects {
                                let covered = req.effects.iter().any(|allowed| {
                                    allowed == impl_eff
                                        || impl_eff
                                            .strip_prefix(allowed.as_str())
                                            .is_some_and(|rest| rest.starts_with('.'))
                                });
                                if !covered {
                                    self.diags.push(Diagnostic::error(
                                        "E0321",
                                        format!(
                                            "method `{}` in `impl {} for {target_name}` declares effect `{impl_eff}` not permitted by trait `{}`",
                                            m.name.name, tr_ident.name, tr_ident.name
                                        ),
                                        m.name.span,
                                    ));
                                }
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0321",
                                format!(
                                    "method `{}` is not a member of trait `{}`",
                                    m.name.name, tr_ident.name
                                ),
                                m.name.span,
                            ));
                        }
                    }

                    let canonical = format!("{target_name}::{}", m.name.name);
                    let key = (target_name.clone(), m.name.name.clone());
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        self.out.methods.entry(key)
                    {
                        entry.insert(MethodSignature {
                            canonical_name: canonical.clone(),
                            receiver,
                            params: params.clone(),
                            return_type: return_type.clone(),
                            effects: effects.clone(),
                        });
                        self.out.fn_signatures.insert(
                            canonical.clone(),
                            FnSignature {
                                name: canonical,
                                params,
                                return_type,
                                effects,
                            },
                        );
                    } else {
                        self.diags.push(Diagnostic::error(
                            "E0202",
                            format!("duplicate method `{}` in `impl {target_name}`", m.name.name),
                            m.name.span,
                        ));
                    }
                }

                // Check for missing required trait methods (E0320)
                if let Some((tr_ident, info)) = &trait_info {
                    for req in &info.methods {
                        if !implemented_names.contains(&req.name) {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0320",
                                    format!(
                                        "missing required method `{}` in `impl {} for {target_name}`",
                                        req.name, tr_ident.name
                                    ),
                                    imp.span,
                                )
                                .with_help(format!(
                                    "implement `fn {}(...)` inside `impl {} for {target_name}`",
                                    req.name, tr_ident.name
                                )),
                            );
                        }
                    }
                }
                self.current_self = prev_self;
            }
        }

        // Pass 2: check bodies
        for item in &program.items {
            match item {
                Item::Function(f) => self.check_function(f, &f.name.name),
                Item::Impl(imp) => {
                    let target_name = imp.target.name.clone();
                    let valid = self.out.structs.contains_key(&target_name)
                        || self.out.enums.contains_key(&target_name)
                        || (imp.trait_name.is_some()
                            && builtin_type_from_name(&target_name).is_some());
                    if !valid {
                        continue;
                    }
                    let prev_self = self.current_self.replace(target_name.clone());
                    for m in &imp.methods {
                        let canonical = format!("{target_name}::{}", m.name.name);
                        self.check_function(m, &canonical);
                    }
                    self.current_self = prev_self;
                }
                Item::Const(c) => {
                    let expected = self.resolve_type_expr(&c.ty);
                    let actual = self.check_expr(&c.value, Some(&expected));
                    self.require_same_type(&expected, &actual, c.value.span, "constant initializer");
                }
                _ => {}
            }
        }
    }

    fn nominal_has_cycle(&self, name: &str, visiting: &mut HashSet<String>) -> bool {
        if !visiting.insert(name.to_string()) {
            return true;
        }
        if let Some(info) = self.out.structs.get(name) {
            for (_, fty) in &info.fields {
                if self.type_reaches_nominal_cycle(fty, visiting) {
                    return true;
                }
            }
        }
        if let Some(info) = self.out.enums.get(name) {
            for v in &info.variants {
                for fty in &v.fields {
                    if self.type_reaches_nominal_cycle(fty, visiting) {
                        return true;
                    }
                }
            }
        }
        visiting.remove(name);
        false
    }

    fn type_reaches_nominal_cycle(&self, ty: &Type, visiting: &mut HashSet<String>) -> bool {
        match ty {
            Type::Struct(s) | Type::Enum(s) => self.nominal_has_cycle(s, visiting),
            Type::Tuple(elems) => elems
                .iter()
                .any(|e| self.type_reaches_nominal_cycle(e, visiting)),
            Type::Result(ok, err) => {
                self.type_reaches_nominal_cycle(ok, visiting)
                    || self.type_reaches_nominal_cycle(err, visiting)
            }
            Type::Option(inner) => self.type_reaches_nominal_cycle(inner, visiting),
            _ => false,
        }
    }

    fn resolve_type_expr(&mut self, te: &TypeExpr) -> Type {
        match &te.kind {
            TypeExprKind::Reference { mutable, inner } => Type::Ref {
                mutable: *mutable,
                inner: Box::new(self.resolve_type_expr(inner)),
            },
            TypeExprKind::Tuple(elems) => {
                if elems.is_empty() {
                    Type::Unit
                } else {
                    Type::Tuple(elems.iter().map(|e| self.resolve_type_expr(e)).collect())
                }
            }
            TypeExprKind::Slice(elem) => Type::Slice(Box::new(self.resolve_type_expr(elem))),
            TypeExprKind::MutSlice(elem) => Type::MutSlice(Box::new(self.resolve_type_expr(elem))),
            TypeExprKind::RawPtr { mutable, inner } => {
                let inner_ty = self.resolve_type_expr(inner);
                if contains_ref_type(&inner_ty) {
                    self.diags.push(Diagnostic::error(
                        "E0312",
                        format!("raw pointer cannot point to reference or slice type `{inner_ty}`"),
                        te.span,
                    ));
                }
                Type::RawPtr {
                    mutable: *mutable,
                    inner: Box::new(inner_ty),
                }
            }
            TypeExprKind::Fn {
                params,
                return_type,
            } => Type::Fn {
                params: params.iter().map(|p| self.resolve_type_expr(p)).collect(),
                return_type: Box::new(self.resolve_type_expr(return_type)),
            },
            TypeExprKind::Named { path, args } => {
                let name = path.last().map(|i| i.name.as_str()).unwrap_or("");
                match name {
                    "Unit" => Type::Unit,
                    "Never" => Type::Never,
                    "Bool" => Type::Bool,
                    "String" => Type::String,
                    "Bytes" => Type::Vec(Box::new(Type::Int(IntType::U8))),
                    "Int8" => Type::Int(IntType::I8),
                    "Int16" => Type::Int(IntType::I16),
                    "Int32" => Type::Int(IntType::I32),
                    "Int64" => Type::Int(IntType::I64),
                    "UInt8" => Type::Int(IntType::U8),
                    "UInt16" => Type::Int(IntType::U16),
                    "UInt32" => Type::Int(IntType::U32),
                    "UInt64" => Type::Int(IntType::U64),
                    "Float32" => Type::Float32,
                    "Float64" => Type::Float64,
                    "BigDecimal" => Type::BigDecimal,
                    "DynamicMoney" => Type::DynamicMoney,
                    "Percentage" => Type::Percentage,
                    "RoundingMode" => Type::RoundingMode,
                    "DecimalError" => Type::DecimalError,
                    "Error" => Type::Error,
                    "Arena" => Type::Arena,
                    "CancelToken" => Type::CancelToken,
                    "TaskGroup" => {
                        if args.len() == 1 {
                            let inner = self.type_arg_as_type(&args[0], te.span);
                            Type::TaskGroup(Box::new(inner))
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`TaskGroup` requires 1 type argument: `TaskGroup<T>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "TaskReport" => {
                        if args.len() == 1 {
                            let inner = self.type_arg_as_type(&args[0], te.span);
                            Type::TaskReport(Box::new(inner))
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`TaskReport` requires 1 type argument: `TaskReport<T>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "Decimal" => {
                        if args.is_empty() {
                            Type::Decimal
                        } else if args.len() == 2 {
                            match (&args[0], &args[1]) {
                                (TypeArg::IntConst(p, _), TypeArg::IntConst(s, _)) => {
                                    let (p_u8, s_u8) = (*p as u8, *s as u8);
                                    if *p <= 255
                                        && *s <= 255
                                        && Type::validate_decimal_fixed(p_u8, s_u8)
                                    {
                                        Type::DecimalFixed {
                                            precision: p_u8,
                                            scale: s_u8,
                                        }
                                    } else {
                                        self.diags.push(Diagnostic::error(
                                            "E0307",
                                            format!(
                                                "invalid Decimal<P, S> parameters: precision={p}, scale={s} (requires 1 <= P <= 38 and 0 <= S <= P)"
                                            ),
                                            te.span,
                                        ));
                                        Type::Poison
                                    }
                                }
                                _ => {
                                    self.diags.push(Diagnostic::error(
                                        "E0307",
                                        "Decimal<P, S> requires two integer parameters",
                                        te.span,
                                    ));
                                    Type::Poison
                                }
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0307",
                                "Decimal expects either 0 parameters or `<P, S>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "Result" => {
                        if args.len() == 2 {
                            let ok = self.type_arg_as_type(&args[0], te.span);
                            let err = self.type_arg_as_type(&args[1], te.span);
                            Type::Result(Box::new(ok), Box::new(err))
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`Result` requires 2 type arguments: `Result<T, E>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "Option" => {
                        if args.len() == 1 {
                            let inner = self.type_arg_as_type(&args[0], te.span);
                            Type::Option(Box::new(inner))
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`Option` requires 1 type argument: `Option<T>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "Vec" => {
                        if args.len() == 1 {
                            let elem = self.type_arg_as_type(&args[0], te.span);
                            Type::Vec(Box::new(elem))
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`Vec` requires 1 type argument: `Vec<T>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "Box" => {
                        if args.len() == 1 {
                            let inner = self.type_arg_as_type(&args[0], te.span);
                            if contains_ref_type(&inner) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0312",
                                        format!("`Box<{inner}>` cannot store a reference or slice type"),
                                        te.span,
                                    )
                                    .with_help("store an owned value inside `Box<T>` instead of `&T`/`&mut T`/`&[T]`"),
                                );
                                return Type::Poison;
                            }
                            Type::Box(Box::new(inner))
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`Box` requires 1 type argument: `Box<T>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "HashSet" => {
                        if args.len() == 1 {
                            let elem = self.type_arg_as_type(&args[0], te.span);
                            if !is_valid_hashmap_key(&elem) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0313",
                                        format!(
                                            "type `{elem}` cannot be used as a `HashSet` element; supported types are `String`, fixed-width integers, `Bool`, and `Decimal`"
                                        ),
                                        te.span,
                                    )
                                    .with_help(
                                        "use `String`, an integer type, `Bool`, or `Decimal` as the set element type",
                                    ),
                                );
                                return Type::Poison;
                            }
                            Type::HashSet(Box::new(elem))
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`HashSet` requires 1 type argument: `HashSet<T>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "HashMap" => {
                        if args.len() == 2 {
                            let key = self.type_arg_as_type(&args[0], te.span);
                            let val = self.type_arg_as_type(&args[1], te.span);
                            if !is_valid_hashmap_key(&key) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0313",
                                        format!(
                                            "type `{key}` cannot be used as a `HashMap` key; supported key types are `String`, `Int64`, `Bool`, and `Decimal`"
                                        ),
                                        te.span,
                                    )
                                    .with_help(
                                        "use `String`, `Int64`, `Bool`, or `Decimal` as the map key type",
                                    ),
                                );
                                return Type::Poison;
                            }
                            Type::HashMap(Box::new(key), Box::new(val))
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`HashMap` requires 2 type arguments: `HashMap<K, V>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "Money" => {
                        if args.len() == 1 {
                            if let Some(cur) = extract_currency_arg(&args[0]) {
                                Type::Money(cur)
                            } else {
                                self.diags.push(Diagnostic::error(
                                    "E0306",
                                    "`Money<C>` requires a currency identifier such as `USD` or `EUR`",
                                    te.span,
                                ));
                                Type::Poison
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0306",
                                "`Money` requires 1 currency parameter: `Money<USD>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "Rate" => {
                        if args.len() == 2 {
                            match (extract_currency_arg(&args[0]), extract_currency_arg(&args[1])) {
                                (Some(from), Some(to)) => Type::Rate { from, to },
                                _ => {
                                    self.diags.push(Diagnostic::error(
                                        "E0306",
                                        "`Rate<From, To>` requires two currency identifiers",
                                        te.span,
                                    ));
                                    Type::Poison
                                }
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0306",
                                "`Rate` requires 2 currency parameters: `Rate<USD, EUR>`",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    "Self" => {
                        if let Some(sname) = self.current_self.clone() {
                            self.resolve_self_name(&sname)
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0203",
                                "`Self` is only valid inside an `impl` block",
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                    other => {
                        if self.out.structs.contains_key(other) {
                            Type::Struct(other.to_string())
                        } else if self.out.enums.contains_key(other) {
                            Type::Enum(other.to_string())
                        } else if self.res.top_level.contains_key(other) {
                            Type::Named(other.to_string())
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0203",
                                format!("undefined type `{other}`"),
                                te.span,
                            ));
                            Type::Poison
                        }
                    }
                }
            }
        }
    }

    fn type_arg_as_type(&mut self, arg: &TypeArg, fallback_span: Span) -> Type {
        match arg {
            TypeArg::Type(t) => self.resolve_type_expr(t),
            TypeArg::IntConst(_, sp) => {
                self.diags.push(Diagnostic::error(
                    "E0301",
                    "expected a type argument, found an integer constant",
                    *sp,
                ));
                let _ = fallback_span;
                Type::Poison
            }
        }
    }

    fn check_function(&mut self, func: &FunctionDecl, sig_key: &str) {
        let Some(sig) = self.out.fn_signatures.get(sig_key).cloned() else {
            return;
        };

        for (param, p_ty) in func.params.iter().zip(sig.params.iter()) {
            if let Some(&sym_id) = self.res.node_symbols.get(&param.id) {
                self.out.symbol_types.insert(sym_id, p_ty.clone());
            }
        }

        let prev_ret = std::mem::replace(&mut self.current_return, sig.return_type.clone());
        let body_ty = self.check_block(&func.body, Some(&sig.return_type));
        self.current_return = prev_ret;

        // If function returns non-Unit and block does not end with a return/Never, verify tail matches
        if sig.return_type != Type::Unit
            && body_ty != Type::Never
            && !body_ty.is_poison()
            && !sig.return_type.is_poison()
            && body_ty != sig.return_type
        {
            self.diags.push(Diagnostic::error(
                "E0304",
                format!(
                    "function `{}` expects return type `{}`, found `{}`",
                    sig_key, sig.return_type, body_ty
                ),
                func.body.span,
            ));
        }
    }

    fn check_block(&mut self, block: &Block, expected: Option<&Type>) -> Type {
        let mut diverges = false;
        for stmt in &block.stmts {
            if self.check_stmt(stmt) {
                diverges = true;
            }
        }
        if let Some(tail) = &block.tail {
            let ty = self.check_expr(tail, expected);
            if expected == Some(&Type::Unit) && ty.is_result() {
                self.diags.push(
                    Diagnostic::warning(
                        "W0101",
                        format!("unused `Result` value of type `{ty}` must be handled"),
                        tail.span,
                    )
                    .with_help("bind and handle the result, or explicitly discard it with `discard(...)` or `.discard()`"),
                );
            }
            if diverges { Type::Never } else { ty }
        } else if diverges {
            Type::Never
        } else {
            Type::Unit
        }
    }

    /// Returns `true` if the statement unconditionally diverges (e.g. `return`).
    fn check_stmt(&mut self, stmt: &Stmt) -> bool {
        match &stmt.kind {
            StmtKind::Let {
                name, ty, init, ..
            } => {
                let annotated = ty.as_ref().map(|t| self.resolve_type_expr(t));
                let init_ty = self.check_expr(init, annotated.as_ref());
                let final_ty = if let Some(exp) = annotated {
                    self.require_same_type(&exp, &init_ty, init.span, "variable initializer");
                    exp
                } else {
                    init_ty.clone()
                };

                if name.is_none() {
                    // `let _ = expr` MUST STILL WARN on unused Result (VELO-ADR-004 / DEC-05)!
                    if final_ty.is_result() {
                        self.diags.push(
                            Diagnostic::warning(
                                "W0101",
                                format!("unused `Result` value of type `{final_ty}` discarded with `_`"),
                                stmt.span,
                            )
                            .with_help("handle the `Result` or discard it explicitly with `discard(...)`"),
                        );
                    }
                } else if let Some(&sym_id) = self.res.node_symbols.get(&stmt.id) {
                    self.out.symbol_types.insert(sym_id, final_ty);
                }
                false
            }
            StmtKind::Assign { target, value } => {
                if let Some(&sym_id) = self.res.node_symbols.get(&stmt.id) {
                    let sym = self.res.symbol(sym_id);
                    let root_ty = self
                        .out
                        .symbol_types
                        .get(&sym_id)
                        .cloned()
                        .unwrap_or(Type::Poison);
                    match target {
                        AssignTarget::Var(id) => {
                            match sym.kind {
                                SymbolKind::Local { mutable: true } => {}
                                SymbolKind::Local { mutable: false } | SymbolKind::Param => {
                                    self.diags.push(
                                        Diagnostic::error(
                                            "E0401",
                                            format!("cannot assign to immutable variable `{}`", id.name),
                                            id.span,
                                        )
                                        .with_label(sym.span, "declared as immutable here")
                                        .with_help(format!("declare as `let mut {}` to allow mutation", id.name)),
                                    );
                                }
                                _ => {
                                    self.diags.push(Diagnostic::error(
                                        "E0401",
                                        format!("`{}` is not a mutable variable", id.name),
                                        id.span,
                                    ));
                                }
                            }
                            let val_ty = self.check_expr(value, Some(&root_ty));
                            self.require_same_type(&root_ty, &val_ty, value.span, "assignment");
                        }
                        AssignTarget::Field { root, steps } => {
                            let is_mut_ref = matches!(root_ty, Type::Ref { mutable: true, .. });
                            let is_mut_local = matches!(sym.kind, SymbolKind::Local { mutable: true })
                                && !matches!(root_ty, Type::Ref { mutable: false, .. });
                            if !is_mut_ref && !is_mut_local {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0401",
                                        format!("cannot mutate field of immutable variable `{}`", root.name),
                                        root.span,
                                    )
                                    .with_label(sym.span, "declared as immutable here")
                                    .with_help(format!("declare as `let mut {}` or pass `&mut` to allow field mutation", root.name)),
                                );
                            }
                            let field_ty = self.resolve_field_steps(&root_ty, steps);
                            let val_ty = self.check_expr(value, Some(&field_ty));
                            self.require_same_type(&field_ty, &val_ty, value.span, "field assignment");
                        }
                        AssignTarget::Index { root, index } => {
                            let is_mut_ref = matches!(root_ty, Type::Ref { mutable: true, .. });
                            let is_mut_local = matches!(sym.kind, SymbolKind::Local { mutable: true })
                                && !matches!(root_ty, Type::Ref { mutable: false, .. });
                            let base_ty = match &root_ty {
                                Type::Ref { inner, .. } => inner.as_ref(),
                                other => other,
                            };
                            let is_mut_slice = matches!(base_ty, Type::MutSlice(_));
                            if matches!(base_ty, Type::Slice(_)) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0401",
                                        format!("cannot mutate index of immutable slice `{}`", root.name),
                                        root.span,
                                    )
                                    .with_help("use a mutable slice `&mut [T]` via `.as_mut_slice()` or `.slice_mut(a, b)`"),
                                );
                            } else if !is_mut_slice && !is_mut_ref && !is_mut_local {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0401",
                                        format!("cannot mutate index of immutable collection `{}`", root.name),
                                        root.span,
                                    )
                                    .with_label(sym.span, "declared as immutable here")
                                    .with_help(format!("declare as `let mut {}` or pass `&mut` to allow indexed mutation", root.name)),
                                );
                            }
                            let idx_ty = self.check_expr(index, Some(&Type::Int(IntType::I64)));
                            self.require_same_type(
                                &Type::Int(IntType::I64),
                                &idx_ty,
                                index.span,
                                "index expression",
                            );
                            if let Type::Vec(elem_ty) | Type::MutSlice(elem_ty) | Type::Slice(elem_ty) = base_ty {
                                let val_ty = self.check_expr(value, Some(elem_ty));
                                self.require_same_type(
                                    elem_ty,
                                    &val_ty,
                                    value.span,
                                    "indexed assignment",
                                );
                            } else if !base_ty.is_poison() {
                                let _ = self.check_expr(value, None);
                                self.diags.push(Diagnostic::error(
                                    "E0301",
                                    format!("cannot index-assign into non-collection type `{base_ty}`"),
                                    root.span,
                                ));
                            } else {
                                let _ = self.check_expr(value, None);
                            }
                        }
                    }
                } else {
                    let _ = self.check_expr(value, None);
                }
                false
            }
            StmtKind::Return(expr) => {
                let expected = self.current_return.clone();
                match expr {
                    Some(e) => {
                        let actual = self.check_expr(e, Some(&expected));
                        self.require_same_type(&expected, &actual, e.span, "return value");
                    }
                    None => {
                        self.require_same_type(&expected, &Type::Unit, stmt.span, "return value");
                    }
                }
                true
            }
            StmtKind::Discard(expr) => {
                // Explicit intentional discard: allowed for any expression (including Result) without W0101
                let _ = self.check_expr(expr, None);
                false
            }
            StmtKind::Assert { cond, message } => {
                let cond_ty = self.check_expr(cond, Some(&Type::Bool));
                self.require_same_type(&Type::Bool, &cond_ty, cond.span, "assert condition");
                if let Some(m) = message {
                    let msg_ty = self.check_expr(m, Some(&Type::String));
                    self.require_same_type(&Type::String, &msg_ty, m.span, "assert message");
                }
                false
            }
            StmtKind::While { cond, body } => {
                let cond_ty = self.check_expr(cond, Some(&Type::Bool));
                self.require_same_type(&Type::Bool, &cond_ty, cond.span, "while condition");
                self.loop_depth += 1;
                let _ = self.check_block(body, Some(&Type::Unit));
                self.loop_depth -= 1;
                false
            }
            StmtKind::For { iter, body, .. } => {
                let var_ty = match iter {
                    ForIter::Range { start, end } => {
                        let st = self.check_expr(start, Some(&Type::Int(IntType::I64)));
                        let et = self.check_expr(end, Some(&Type::Int(IntType::I64)));
                        self.require_same_type(
                            &Type::Int(IntType::I64),
                            &st,
                            start.span,
                            "for range start",
                        );
                        self.require_same_type(
                            &Type::Int(IntType::I64),
                            &et,
                            end.span,
                            "for range end",
                        );
                        Type::Int(IntType::I64)
                    }
                    ForIter::Collection(col) => {
                        let col_ty = self.check_expr(col, None);
                        let base = match &col_ty {
                            Type::Ref { inner, .. } => inner.as_ref(),
                            other => other,
                        };
                        match base {
                            Type::Vec(elem)
                            | Type::Slice(elem)
                            | Type::MutSlice(elem)
                            | Type::HashSet(elem) => elem.as_ref().clone(),
                            Type::Poison => Type::Poison,
                            other => {
                                self.diags.push(Diagnostic::error(
                                    "E0301",
                                    format!("cannot iterate over non-collection type `{other}`"),
                                    col.span,
                                ));
                                Type::Poison
                            }
                        }
                    }
                };
                if let Some(&sym_id) = self.res.node_symbols.get(&stmt.id) {
                    self.out.symbol_types.insert(sym_id, var_ty);
                }
                self.loop_depth += 1;
                let _ = self.check_block(body, Some(&Type::Unit));
                self.loop_depth -= 1;
                false
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.loop_depth == 0 {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        "`break` or `continue` used outside of a loop",
                        stmt.span,
                    ));
                }
                true
            }
            StmtKind::Expr(expr) => {
                let ty = self.check_expr(expr, None);
                if ty.is_result() {
                    self.diags.push(
                        Diagnostic::warning(
                            "W0101",
                            format!("unused `Result` value of type `{ty}` must be handled"),
                            expr.span,
                        )
                        .with_help("bind and handle the result, or explicitly discard it with `discard(...)` or `.discard()`"),
                    );
                }
                ty == Type::Never
            }
        }
    }

    fn check_expr(&mut self, expr: &Expr, expected: Option<&Type>) -> Type {
        let ty = self.check_expr_inner(expr, expected);
        self.out.expr_types.insert(expr.id, ty.clone());
        ty
    }

    fn check_expr_inner(&mut self, expr: &Expr, expected: Option<&Type>) -> Type {
        match &expr.kind {
            ExprKind::Error => Type::Poison,
            ExprKind::Literal(lit) => self.check_literal(lit, expected, expr.span),
            ExprKind::Path { segments, type_args } => {
                self.check_path(expr.id, segments, type_args, expected, expr.span)
            }
            ExprKind::Unary { op, operand } => {
                // Allow signed minimum literals like `-128i8`, `-32768i16`, `-2147483648i32`, `-9223372036854775808i64`
                if *op == UnaryOp::Neg
                    && let ExprKind::Literal(Literal::Int { raw, radix, suffix }) = &operand.kind
                {
                    let target_it = if let Some(suf) = suffix {
                        map_ast_int_suffix(*suf)
                    } else if let Some(Type::Int(it)) = expected {
                        *it
                    } else {
                        IntType::I64
                    };
                    if !target_it.is_signed() {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("unary `-` cannot be applied to unsigned `{}`", target_it.as_str()),
                            expr.span,
                        ));
                        self.out.expr_types.insert(operand.id, Type::Int(target_it));
                        return Type::Poison;
                    }
                    let parsed = i128::from_str_radix(raw, *radix).ok();
                    let neg_val = parsed.and_then(|v| v.checked_neg());
                    if neg_val.is_none_or(|v| !target_it.fits_i128(v)) {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "integer literal `-{raw}` does not fit in `{}`",
                                target_it.as_str()
                            ),
                            expr.span,
                        ));
                    }
                    self.out.expr_types.insert(operand.id, Type::Int(target_it));
                    return Type::Int(target_it);
                }

                let inner_hint = if matches!(op, UnaryOp::Deref | UnaryOp::Ref | UnaryOp::RefMut) {
                    None
                } else {
                    expected
                };
                let inner = self.check_expr(operand, inner_hint);
                if inner.is_poison() {
                    return Type::Poison;
                }
                match op {
                    UnaryOp::Deref => {
                        if let Type::Ref { inner: target, .. } | Type::Box(target) = inner {
                            if !self.is_type_copy_semantic(&target) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0402",
                                        format!("cannot move non-Copy type `{target}` out of a reference or `Box`"),
                                        expr.span,
                                    )
                                    .with_help("use `.as_ref()` to borrow or `.into_inner()` to consume a `Box<T>`"),
                                );
                            }
                            *target
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("cannot dereference non-reference type `{inner}`"),
                                expr.span,
                            ));
                            Type::Poison
                        }
                    }
                    UnaryOp::Neg => {
                        if inner.is_numeric_decimal()
                            || inner.is_float()
                            || matches!(inner, Type::Int(it) if it.is_signed())
                        {
                            inner
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("unary `-` cannot be applied to `{inner}`"),
                                expr.span,
                            ));
                            Type::Poison
                        }
                    }
                    UnaryOp::BitNot => {
                        if inner.is_int() {
                            inner
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("bitwise `~` requires an integer operand, found `{inner}`"),
                                expr.span,
                            ));
                            Type::Poison
                        }
                    }
                    UnaryOp::Not => {
                        self.require_same_type(&Type::Bool, &inner, operand.span, "logical negation");
                        Type::Bool
                    }
                    UnaryOp::Ref => {
                        if self.expr_root_symbol(operand).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0401",
                                "borrow `&` requires a variable or field path",
                                operand.span,
                            ));
                            return Type::Poison;
                        }
                        Type::Ref {
                            mutable: false,
                            inner: Box::new(inner),
                        }
                    }
                    UnaryOp::RefMut => {
                        if let Some((sym_id, has_steps)) = self.expr_root_symbol(operand) {
                            let sym = self.res.symbol(sym_id);
                            let root_ty = self.out.symbol_types.get(&sym_id);
                            let is_mut_ref = matches!(root_ty, Some(Type::Ref { mutable: true, .. }));
                            if !matches!(sym.kind, SymbolKind::Local { mutable: true })
                                && !(has_steps && is_mut_ref)
                                || has_steps && !self.is_mutable_place(operand)
                            {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0401",
                                        format!("cannot borrow immutable variable `{}` as mutable", sym.name),
                                        expr.span,
                                    )
                                    .with_label(sym.span, "declared as immutable here")
                                    .with_help(format!("declare as `let mut {}` to allow mutable borrows", sym.name)),
                                );
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0401",
                                "mutable borrow `&mut` requires a mutable variable or field path",
                                operand.span,
                            ));
                            return Type::Poison;
                        }
                        Type::Ref {
                            mutable: true,
                            inner: Box::new(inner),
                        }
                    }
                }
            }
            ExprKind::Binary { op, lhs, rhs } => self.check_binary(*op, lhs, rhs, expected, expr.span),
            ExprKind::Call { callee, args } => self.check_call(expr.id, callee, args, expected, expr.span),
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => self.check_method_call(expr.id, receiver, method, args, expr.span),
            ExprKind::Field { receiver, field } => {
                let recv_ty = self.check_expr(receiver, None);
                self.check_field_access(&recv_ty, field)
            }
            ExprKind::TupleIndex {
                receiver,
                index,
                index_span,
            } => {
                let recv_ty = self.check_expr(receiver, None);
                self.check_tuple_index(&recv_ty, *index, *index_span)
            }
            ExprKind::StructLiteral { name, fields, .. } => {
                self.check_struct_literal(expr.id, name, fields, expr.span)
            }
            ExprKind::Tuple(elems) => {
                let hints = match expected {
                    Some(Type::Tuple(h)) => Some(h.as_slice()),
                    _ => None,
                };
                let mut elem_tys = Vec::with_capacity(elems.len());
                for (i, e) in elems.iter().enumerate() {
                    let hint = hints.and_then(|h| h.get(i));
                    elem_tys.push(self.check_expr(e, hint));
                }
                Type::Tuple(elem_tys)
            }
            ExprKind::ArrayLiteral(elems) => {
                let elem_hint = match expected {
                    Some(Type::Vec(e)) => Some(e.as_ref().clone()),
                    _ => None,
                };
                if elems.is_empty() {
                    if let Some(et) = elem_hint {
                        Type::Vec(Box::new(et))
                    } else {
                        self.diags.push(
                            Diagnostic::error(
                                "E0301",
                                "cannot infer element type for empty array literal `[]`",
                                expr.span,
                            )
                            .with_help("annotate the type, e.g. `let mut xs: Vec<Int64> = []`, or use `Vec::<Int64>::new()`"),
                        );
                        Type::Poison
                    }
                } else {
                    let first_ty = self.check_expr(&elems[0], elem_hint.as_ref());
                    for e in &elems[1..] {
                        let et = self.check_expr(e, Some(&first_ty));
                        self.require_same_type(&first_ty, &et, e.span, "array element");
                    }
                    Type::Vec(Box::new(first_ty))
                }
            }
            ExprKind::Index { receiver, index } => {
                let recv_ty = self.check_expr(receiver, None);
                let idx_ty = self.check_expr(index, Some(&Type::Int(IntType::I64)));
                self.require_same_type(
                    &Type::Int(IntType::I64),
                    &idx_ty,
                    index.span,
                    "index expression",
                );
                let base = match &recv_ty {
                    Type::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                match base {
                    Type::Vec(elem) | Type::Slice(elem) | Type::MutSlice(elem) => {
                        elem.as_ref().clone()
                    }
                    Type::Poison => Type::Poison,
                    other => {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("cannot index into non-collection type `{other}`"),
                            receiver.span,
                        ));
                        Type::Poison
                    }
                }
            }
            ExprKind::Slice {
                receiver,
                start,
                end,
            } => {
                let recv_ty = self.check_expr(receiver, None);
                let st_ty = self.check_expr(start, Some(&Type::Int(IntType::I64)));
                let en_ty = self.check_expr(end, Some(&Type::Int(IntType::I64)));
                self.require_same_type(&Type::Int(IntType::I64), &st_ty, start.span, "slice start");
                self.require_same_type(&Type::Int(IntType::I64), &en_ty, end.span, "slice end");
                let base = match &recv_ty {
                    Type::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                match base {
                    Type::Vec(elem) | Type::Slice(elem) => Type::Slice(elem.clone()),
                    Type::MutSlice(elem) => Type::MutSlice(elem.clone()),
                    Type::Poison => Type::Poison,
                    other => {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("cannot slice non-collection type `{other}`"),
                            receiver.span,
                        ));
                        Type::Poison
                    }
                }
            }
            ExprKind::Closure {
                params,
                return_type,
                body,
            } => self.check_closure(expr.id, params, return_type.as_ref(), body, expected, expr.span),
            ExprKind::Cast {
                expr: inner,
                target,
            } => {
                let src_ty = self.check_expr(inner, None);
                let dst_ty = self.resolve_type_expr(target);
                if src_ty.is_poison() || dst_ty.is_poison() {
                    return Type::Poison;
                }
                if src_ty == dst_ty {
                    return dst_ty;
                }
                // Explicit `as` conversions permitted between integers, Int -> Decimal, and Float32 <-> Float64
                let allowed = (src_ty.is_int() && dst_ty.is_int())
                    || (src_ty.is_int() && dst_ty == Type::Decimal)
                    || (src_ty.is_float() && dst_ty.is_float());
                if !allowed {
                    self.diags.push(Diagnostic::error(
                        "E0302",
                        format!("explicit cast from `{src_ty}` to `{dst_ty}` is not permitted"),
                        expr.span,
                    ));
                    return Type::Poison;
                }
                dst_ty
            }
            ExprKind::Try(inner) => {
                let inner_ty = self.check_expr(inner, None);
                match inner_ty {
                    Type::Result(ok, err) => {
                        if let Type::Result(_, ret_err) = &self.current_return {
                            let expected_err = ret_err.as_ref().clone();
                            self.require_same_type(&expected_err, &err, expr.span, "`?` error propagation");
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0304",
                                "`?` operator can only be used inside a function returning `Result`",
                                expr.span,
                            ));
                        }
                        *ok
                    }
                    Type::Poison => Type::Poison,
                    other => {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("`?` operator requires `Result<T, E>`, found `{other}`"),
                            expr.span,
                        ));
                        Type::Poison
                    }
                }
            }
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let cond_ty = self.check_expr(cond, Some(&Type::Bool));
                self.require_same_type(&Type::Bool, &cond_ty, cond.span, "`if` condition");
                let then_ty = self.check_block(then_branch, expected);
                if let Some(eb) = else_branch {
                    let else_ty = self.check_expr(eb, expected.or(Some(&then_ty)));
                    if then_ty == Type::Never {
                        else_ty
                    } else if else_ty == Type::Never {
                        then_ty
                    } else {
                        self.require_same_type(&then_ty, &else_ty, eb.span, "`else` branch");
                        then_ty
                    }
                } else {
                    Type::Unit
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.check_match(scrutinee, arms, expected, expr.span)
            }
            ExprKind::Block(b) => self.check_block(b, expected),
            ExprKind::UnsafeBlock(b) => {
                self.unsafe_depth += 1;
                let ty = self.check_block(b, expected);
                self.unsafe_depth -= 1;
                ty
            }
        }
    }

    fn check_literal(&mut self, lit: &Literal, expected: Option<&Type>, span: Span) -> Type {
        match lit {
            Literal::Unit => Type::Unit,
            Literal::Bool(_) => Type::Bool,
            Literal::String(_) => Type::String,
            Literal::Float32(_) => Type::Float32,
            Literal::Float64(_) => Type::Float64,
            Literal::Int { raw, radix, suffix } => {
                let parsed = i128::from_str_radix(raw, *radix);
                let val = match parsed {
                    Ok(v) => v,
                    Err(_) => {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("integer literal `{raw}` is out of range"),
                            span,
                        ));
                        return Type::Poison;
                    }
                };
                if let Some(suf) = suffix {
                    let it = map_ast_int_suffix(*suf);
                    if !it.fits_i128(val) {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("integer literal `{raw}` does not fit in `{}`", it.as_str()),
                            span,
                        ));
                    }
                    return Type::Int(it);
                }
                // Contextual integer unification (compile-time literal typing, NOT runtime coercion)
                if let Some(Type::Int(it)) = expected {
                    if !it.fits_i128(val) {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("integer literal `{raw}` does not fit in `{}`", it.as_str()),
                            span,
                        ));
                    }
                    return Type::Int(*it);
                }
                if !IntType::I64.fits_i128(val) {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!("integer literal `{raw}` overflows default `Int64`"),
                        span,
                    ));
                }
                Type::Int(IntType::I64)
            }
            Literal::Decimal(raw) => {
                let dec = match Decimal::parse_str(raw) {
                    Ok(d) => d,
                    Err(e) => {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("decimal literal `{raw}` is invalid or out of 38-digit precision ({e:?})"),
                            span,
                        ));
                        return Type::Poison;
                    }
                };
                match expected {
                    Some(Type::DecimalFixed { precision, scale }) => {
                        if dec.validate_fixed(*precision, *scale).is_err() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("decimal literal `{raw}` does not fit exactly in `Decimal<{precision}, {scale}>` without precision loss"),
                                span,
                            ));
                        }
                        Type::DecimalFixed {
                            precision: *precision,
                            scale: *scale,
                        }
                    }
                    Some(Type::BigDecimal) => Type::BigDecimal,
                    Some(Type::Float32) | Some(Type::Float64) => {
                        // NEVER implicitly materialize an exact decimal literal as a binary float!
                        Type::Decimal
                    }
                    _ => Type::Decimal,
                }
            }
        }
    }

    fn check_path(
        &mut self,
        node_id: NodeId,
        segments: &[Ident],
        _type_args: &[TypeArg],
        expected: Option<&Type>,
        span: Span,
    ) -> Type {
        if segments.len() == 2 && segments[0].name == "RoundingMode" {
            if RoundingMode::from_name(&segments[1].name).is_some() {
                return Type::RoundingMode;
            }
            self.diags.push(Diagnostic::error(
                "E0201",
                format!("unknown RoundingMode variant `{}`", segments[1].name),
                segments[1].span,
            ));
            return Type::Poison;
        }
        if segments.len() == 2 && segments[0].name == "DecimalError" {
            if DecimalError::from_name(&segments[1].name).is_some() {
                return Type::DecimalError;
            }
            self.diags.push(Diagnostic::error(
                "E0201",
                format!("unknown DecimalError variant `{}`", segments[1].name),
                segments[1].span,
            ));
            return Type::Poison;
        }
        // Unit enum variant constructor (`EnumName::Variant` or `Self::Variant`)
        if segments.len() == 2 {
            let resolved_enum = if segments[0].name == "Self" {
                self.current_self.clone()
            } else {
                Some(segments[0].name.clone())
            };
            if let Some(ename) = resolved_enum
                && let Some(einfo) = self.out.enums.get(&ename).cloned()
            {
                if let Some((v_idx, vinfo)) = einfo
                    .variants
                    .iter()
                    .enumerate()
                    .find(|(_, v)| v.name == segments[1].name)
                {
                    if !vinfo.fields.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!(
                                "enum variant `{ename}::{}` expects {} argument(s)",
                                vinfo.name,
                                vinfo.fields.len()
                            ),
                            span,
                        ));
                        return Type::Poison;
                    }
                    self.out
                        .resolved_enum_variants
                        .insert(node_id, (ename.clone(), v_idx as u32));
                    return Type::Enum(ename);
                }
                self.diags.push(Diagnostic::error(
                    "E0309",
                    format!("enum `{ename}` has no variant named `{}`", segments[1].name),
                    segments[1].span,
                ));
                return Type::Poison;
            }
        }
        if segments.len() == 1 {
            if segments[0].name == "None" {
                if let Some(Type::Option(inner)) = expected {
                    return Type::Option(inner.clone());
                }
                self.diags.push(
                    Diagnostic::error(
                        "E0301",
                        "cannot infer type for `None`; provide an explicit `Option<T>` annotation",
                        span,
                    )
                    .with_help("annotate the variable or return type, e.g. `let x: Option<Decimal> = None`"),
                );
                return Type::Poison;
            }
            if let Some(&sym_id) = self.res.node_symbols.get(&node_id) {
                if let Some(ty) = self.out.symbol_types.get(&sym_id) {
                    return ty.clone();
                }
                let sym = self.res.symbol(sym_id);
                if sym.kind == SymbolKind::Builtin {
                    return Type::Named(sym.name.clone());
                }
                if sym.kind == SymbolKind::Function {
                    if let Some(sig) = self.out.fn_signatures.get(&sym.name).cloned() {
                        if !sig.effects.is_empty() {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0501",
                                    format!(
                                        "function `{}` declares effects [{}] and cannot be used as a pure function value",
                                        sym.name,
                                        sig.effects.join(", ")
                                    ),
                                    span,
                                )
                                .with_help("first-class `fn(...) -> ...` values must be pure in VELO v0.3"),
                            );
                        }
                        return Type::Fn {
                            params: sig.params,
                            return_type: Box::new(sig.return_type),
                        };
                    }
                    return Type::Named(sym.name.clone());
                }
                if sym.kind == SymbolKind::ExternFunction {
                    self.diags.push(Diagnostic::error(
                        "E0501",
                        format!("`extern \"C\"` function `{}` cannot be passed as a pure function value", sym.name),
                        span,
                    ));
                    return Type::Poison;
                }
            }
            return Type::Poison;
        }
        let _ = span;
        Type::Poison
    }

    fn check_binary(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        expected: Option<&Type>,
        span: Span,
    ) -> Type {
        // Logical operators require Bool operands
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let lt = self.check_expr(lhs, Some(&Type::Bool));
            let rt = self.check_expr(rhs, Some(&Type::Bool));
            self.require_same_type(&Type::Bool, &lt, lhs.span, "logical operand");
            self.require_same_type(&Type::Bool, &rt, rhs.span, "logical operand");
            return Type::Bool;
        }

        // Shift operators (`<<`, `>>`): lhs is any fixed-width IntType, rhs is strictly `UInt32` (VELO-SPEC-020)
        if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
            let lt = self.check_expr(lhs, expected);
            let rt = self.check_expr(rhs, Some(&Type::Int(IntType::U32)));
            if lt.is_poison() || rt.is_poison() {
                return Type::Poison;
            }
            if !lt.is_int() {
                self.diags.push(Diagnostic::error(
                    "E0301",
                    format!("shift operator `{op:?}` requires an integer operand, found `{lt}`"),
                    lhs.span,
                ));
                return Type::Poison;
            }
            self.require_same_type(
                &Type::Int(IntType::U32),
                &rt,
                rhs.span,
                "shift amount (must be `UInt32`)",
            );
            return lt;
        }

        // Propagate expected numeric type if arithmetic or bitwise
        let operand_hint = match op {
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Rem
            | BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor => expected,
            _ => None,
        };
        let lt = self.check_expr(lhs, operand_hint);
        let rt = self.check_expr(rhs, if lt.is_poison() { operand_hint } else { Some(&lt) });

        if lt.is_poison() || rt.is_poison() {
            return Type::Poison;
        }

        // Specific financial safety check: Money<C1> vs Money<C2>
        if let (Type::Money(c1), Type::Money(c2)) = (&lt, &rt) {
            if c1 != c2 {
                self.diags.push(
                    Diagnostic::error(
                        "E0306",
                        format!("currency mismatch: cannot combine `Money<{}>` and `Money<{}>`", c1.0, c2.0),
                        span,
                    )
                    .with_help(format!("convert explicitly using a `Rate<{}, {}>` and explicit `RoundingMode`", c2.0, c1.0)),
                );
                return Type::Poison;
            }
            return match op {
                BinaryOp::Add | BinaryOp::Sub => lt,
                BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => Type::Bool,
                BinaryOp::Div => {
                    self.diags.push(Diagnostic::error(
                        "E0305",
                        "direct `/` division is prohibited on monetary/decimal types; specify precision and rounding explicitly",
                        span,
                    ));
                    Type::Poison
                }
                _ => {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("operator `{op:?}` is not valid on `Money<{}>`", c1.0),
                        span,
                    ));
                    Type::Poison
                }
            };
        }

        // Zero implicit conversions between distinct types!
        if lt != rt {
            let is_numeric_mix = (lt.is_int() || lt.is_numeric_decimal() || lt.is_float())
                && (rt.is_int() || rt.is_numeric_decimal() || rt.is_float());
            let code = if is_numeric_mix { "E0302" } else { "E0301" };
            let mut diag = Diagnostic::error(
                code,
                format!("type mismatch: cannot apply `{op:?}` to `{lt}` and `{rt}` (implicit conversions are prohibited)"),
                span,
            );
            if (lt.is_numeric_decimal() && rt.is_float()) || (lt.is_float() && rt.is_numeric_decimal()) {
                diag = diag.with_help("VELO forbids mixing exact `Decimal` with binary `Float32`/`Float64`");
            }
            self.diags.push(diag);
            return Type::Poison;
        }

        // Prohibition of `/` on Decimal types (VELO-ADR-003 / DEC-03)
        if op == BinaryOp::Div && lt.is_numeric_decimal() {
            self.diags.push(
                Diagnostic::error(
                    "E0305",
                    format!("operator `/` is prohibited on `{lt}` to prevent silent non-terminating truncation"),
                    span,
                )
                .with_help("use `.div_exact(rhs)` or `.div_round(rhs, scale, RoundingMode::HALF_EVEN)`"),
            );
            return Type::Poison;
        }

        match op {
            BinaryOp::Add if lt == Type::String => Type::String,
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => {
                if lt.is_int() || lt.is_numeric_decimal() || lt.is_float() {
                    lt
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("arithmetic operator `{op:?}` cannot be applied to `{lt}`"),
                        span,
                    ));
                    Type::Poison
                }
            }
            BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor => {
                if lt.is_int() {
                    lt
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("bitwise operator `{op:?}` requires integer operands, found `{lt}`"),
                        span,
                    ));
                    Type::Poison
                }
            }
            BinaryOp::Eq | BinaryOp::Ne => Type::Bool,
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                if lt.is_int() || lt.is_numeric_decimal() || lt.is_float() {
                    Type::Bool
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("ordering comparison cannot be applied to `{lt}`"),
                        span,
                    ));
                    Type::Poison
                }
            }
            BinaryOp::And | BinaryOp::Or | BinaryOp::Shl | BinaryOp::Shr => unreachable!(),
        }
    }

    fn check_call(
        &mut self,
        call_id: NodeId,
        callee: &Expr,
        args: &[Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Type {
        if let ExprKind::Path { segments, type_args } = &callee.kind {
            // Single-segment builtins and user functions
            if segments.len() == 1 {
                let name = segments[0].name.as_str();
                match name {
                    "print" | "println" => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let arg_ty = self.check_expr(&args[0], None);
                            let printable = match &arg_ty {
                                Type::Ref { inner, .. } => inner.as_ref(),
                                other => other,
                            };
                            if !printable.is_poison()
                                && !matches!(
                                    printable,
                                    Type::String
                                        | Type::Int(_)
                                        | Type::Decimal
                                        | Type::DecimalFixed { .. }
                                        | Type::Percentage
                                        | Type::Bool
                                        | Type::Money(_)
                                )
                            {
                                self.diags.push(Diagnostic::error(
                                    "E0301",
                                    format!("`{name}` does not support values of type `{arg_ty}`"),
                                    args[0].span,
                                ));
                            }
                        }
                        return Type::Unit;
                    }
                    _ if let Some((params, result)) = sys_signature(name) => {
                        if args.len() != params.len() {
                            let msg = format!(
                                "`{name}` expects {} arguments, found {}",
                                params.len(),
                                args.len()
                            );
                            self.diags.push(Diagnostic::error("E0303", msg, span));
                        }
                        for (a, p) in args.iter().zip(&params) {
                            let t = self.check_expr(a, Some(p));
                            self.require_same_type(p, &t, a.span, &format!("`{name}` argument"));
                        }
                        return result;
                    }
                    "__velo_fs_read_bytes" => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let pt = self.check_expr(&args[0], Some(&Type::String));
                            self.require_same_type(&Type::String, &pt, args[0].span, "`__velo_fs_read_bytes` path");
                        }
                        return Type::Result(
                            Box::new(Type::Vec(Box::new(Type::Int(IntType::U8)))),
                            Box::new(Type::Error),
                        );
                    }
                    "__velo_fs_write_bytes" => {
                        let expected_slice = Type::Slice(Box::new(Type::Int(IntType::U8)));
                        if args.len() != 2 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 2 arguments, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let pt = self.check_expr(&args[0], Some(&Type::String));
                            self.require_same_type(&Type::String, &pt, args[0].span, "`__velo_fs_write_bytes` path");
                            let dt = self.check_expr(&args[1], Some(&expected_slice));
                            self.require_same_type(&expected_slice, &dt, args[1].span, "`__velo_fs_write_bytes` data");
                        }
                        return Type::Result(Box::new(Type::Unit), Box::new(Type::Error));
                    }
                    "__velo_fs_exists" => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let pt = self.check_expr(&args[0], Some(&Type::String));
                            self.require_same_type(&Type::String, &pt, args[0].span, "`__velo_fs_exists` path");
                        }
                        return Type::Result(Box::new(Type::Bool), Box::new(Type::Error));
                    }
                    "__velo_io_eprint" => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let mt = self.check_expr(&args[0], Some(&Type::String));
                            self.require_same_type(&Type::String, &mt, args[0].span, "`__velo_io_eprint` message");
                        }
                        return Type::Unit;
                    }
                    "__velo_io_read_line_bytes" => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 0 arguments, found {}", args.len()),
                                span,
                            ));
                        }
                        return Type::Result(
                            Box::new(Type::Vec(Box::new(Type::Int(IntType::U8)))),
                            Box::new(Type::Error),
                        );
                    }
                    "__velo_env_args" => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 0 arguments, found {}", args.len()),
                                span,
                            ));
                        }
                        return Type::Result(
                            Box::new(Type::Vec(Box::new(Type::String))),
                            Box::new(Type::Error),
                        );
                    }
                    "__velo_env_var" => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let nt = self.check_expr(&args[0], Some(&Type::String));
                            self.require_same_type(&Type::String, &nt, args[0].span, "`__velo_env_var` name");
                        }
                        return Type::Result(Box::new(Type::String), Box::new(Type::Error));
                    }
                    "__velo_process_exit" => {
                        let i32_ty = Type::Int(IntType::I32);
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let ct = self.check_expr(&args[0], Some(&i32_ty));
                            self.require_same_type(&i32_ty, &ct, args[0].span, "`__velo_process_exit` code");
                        }
                        return Type::Unit;
                    }
                    "__velo_clock_now_ms" => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 0 arguments, found {}", args.len()),
                                span,
                            ));
                        }
                        return Type::Result(Box::new(Type::Int(IntType::I64)), Box::new(Type::Error));
                    }
                    "__velo_crypto_random_bytes" => {
                        let i64_ty = Type::Int(IntType::I64);
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let lt = self.check_expr(&args[0], Some(&i64_ty));
                            self.require_same_type(&i64_ty, &lt, args[0].span, "`__velo_crypto_random_bytes` len");
                        }
                        return Type::Result(
                            Box::new(Type::Vec(Box::new(Type::Int(IntType::U8)))),
                            Box::new(Type::Error),
                        );
                    }
                    "__velo_crypto_zeroize" => {
                        let expected_slice = Type::MutSlice(Box::new(Type::Int(IntType::U8)));
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let bt = self.check_expr(&args[0], Some(&expected_slice));
                            self.require_same_type(
                                &expected_slice,
                                &bt,
                                args[0].span,
                                "`__velo_crypto_zeroize` buffer",
                            );
                        }
                        return Type::Unit;
                    }
                    "__velo_crypto_ct_eq" => {
                        let expected_slice = Type::Slice(Box::new(Type::Int(IntType::U8)));
                        if args.len() != 2 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 2 arguments, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let at = self.check_expr(&args[0], Some(&expected_slice));
                            let bt = self.check_expr(&args[1], Some(&expected_slice));
                            self.require_same_type(&expected_slice, &at, args[0].span, "ct_eq lhs");
                            self.require_same_type(&expected_slice, &bt, args[1].span, "ct_eq rhs");
                        }
                        return Type::Bool;
                    }
                    "__velo_crypto_ct_select_u8"
                    | "__velo_crypto_ct_select_i16"
                    | "__velo_crypto_ct_select_u32" => {
                        let it = match name {
                            "__velo_crypto_ct_select_u8" => IntType::U8,
                            "__velo_crypto_ct_select_i16" => IntType::I16,
                            _ => IntType::U32,
                        };
                        let val_ty = Type::Int(it);
                        if args.len() != 3 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`{name}` expects 3 arguments, found {}", args.len()),
                                span,
                            ));
                        } else {
                            let ct = self.check_expr(&args[0], Some(&Type::Bool));
                            let at = self.check_expr(&args[1], Some(&val_ty));
                            let bt = self.check_expr(&args[2], Some(&val_ty));
                            self.require_same_type(&Type::Bool, &ct, args[0].span, "ct_select choice");
                            self.require_same_type(&val_ty, &at, args[1].span, "ct_select a");
                            self.require_same_type(&val_ty, &bt, args[2].span, "ct_select b");
                        }
                        return val_ty;
                    }
                    "Ok" => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`Ok` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                            return Type::Poison;
                        }
                        let ok_hint = match expected {
                            Some(Type::Result(ok, _)) => Some(ok.as_ref()),
                            _ => None,
                        };
                        let ok_ty = self.check_expr(&args[0], ok_hint);
                        let err_ty = match expected {
                            Some(Type::Result(_, err)) => err.as_ref().clone(),
                            _ => Type::Error,
                        };
                        return Type::Result(Box::new(ok_ty), Box::new(err_ty));
                    }
                    "Err" => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`Err` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                            return Type::Poison;
                        }
                        let err_hint = match expected {
                            Some(Type::Result(_, err)) => Some(err.as_ref()),
                            _ => None,
                        };
                        let err_ty = self.check_expr(&args[0], err_hint);
                        let ok_ty = match expected {
                            Some(Type::Result(ok, _)) => ok.as_ref().clone(),
                            _ => Type::Unit,
                        };
                        return Type::Result(Box::new(ok_ty), Box::new(err_ty));
                    }
                    "Some" => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`Some` expects 1 argument, found {}", args.len()),
                                span,
                            ));
                            return Type::Poison;
                        }
                        let inner_hint = match expected {
                            Some(Type::Option(inner)) => Some(inner.as_ref()),
                            _ => None,
                        };
                        let inner_ty = self.check_expr(&args[0], inner_hint);
                        return Type::Option(Box::new(inner_ty));
                    }
                    "Error" => {
                        for a in args {
                            let _ = self.check_expr(a, None);
                        }
                        return Type::Error;
                    }
                    _ => {
                        if let Some(sig) = self.out.fn_signatures.get(name).cloned() {
                            if args.len() != sig.params.len() {
                                self.diags.push(Diagnostic::error(
                                    "E0303",
                                    format!(
                                        "function `{name}` expects {} argument(s), found {}",
                                        sig.params.len(),
                                        args.len()
                                    ),
                                    span,
                                ));
                            }
                            for (arg, expected_param) in args.iter().zip(sig.params.iter()) {
                                let actual = self.check_expr(arg, Some(expected_param));
                                self.require_same_type(expected_param, &actual, arg.span, "function argument");
                            }
                            return sig.return_type;
                        }
                    }
                }
            }

            // Associated constructors: `Decimal::from_i64(n)`, `Money::<USD>::new(d)`, `Rate::<USD, EUR>::new(d)`
            if segments.len() == 2 {
                match (segments[0].name.as_str(), segments[1].name.as_str()) {
                    ("Decimal", "from_i64") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Decimal::from_i64` expects 1 argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let a = self.check_expr(&args[0], Some(&Type::Int(IntType::I64)));
                        self.require_same_type(&Type::Int(IntType::I64), &a, args[0].span, "Decimal::from_i64 argument");
                        return Type::Decimal;
                    }
                    ("Decimal", "parse") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Decimal::parse` expects 1 `String` argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let s_ty = self.check_expr(&args[0], Some(&Type::String));
                        self.require_same_type(
                            &Type::String,
                            &s_ty,
                            args[0].span,
                            "Decimal::parse input",
                        );
                        return Type::Result(Box::new(Type::Decimal), Box::new(Type::Error));
                    }
                    ("Int64", "parse") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Int64::parse` expects 1 `String` argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let s_ty = self.check_expr(&args[0], Some(&Type::String));
                        self.require_same_type(
                            &Type::String,
                            &s_ty,
                            args[0].span,
                            "Int64::parse input",
                        );
                        return Type::Result(
                            Box::new(Type::Int(IntType::I64)),
                            Box::new(Type::Error),
                        );
                    }
                    ("Bytes", "new") => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Bytes::new()` takes 0 arguments",
                                span,
                            ));
                        }
                        return Type::Vec(Box::new(Type::Int(IntType::U8)));
                    }
                    ("Arena", "new") => {
                        let i64_ty = Type::Int(IntType::I64);
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Arena::new(capacity_bytes)` expects 1 `Int64` argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let cap_ty = self.check_expr(&args[0], Some(&i64_ty));
                        self.require_same_type(&i64_ty, &cap_ty, args[0].span, "Arena::new capacity");
                        return Type::Result(Box::new(Type::Arena), Box::new(Type::Error));
                    }
                    ("Ptr", "null") | ("Ptr", "null_mut") => {
                        let mutable = segments[1].name == "null_mut";
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`Ptr::{}()` takes 0 arguments", segments[1].name),
                                span,
                            ));
                        }
                        let inner_ty = if type_args.len() == 1 {
                            self.type_arg_as_type(&type_args[0], span)
                        } else if let Some(Type::RawPtr { inner, .. }) = expected {
                            inner.as_ref().clone()
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("cannot infer pointee type for `Ptr::{}()` — specify `Ptr::{}::<T>()`", segments[1].name, segments[1].name),
                                span,
                            ));
                            return Type::Poison;
                        };
                        if contains_ref_type(&inner_ty) {
                            self.diags.push(Diagnostic::error(
                                "E0312",
                                format!("raw pointer cannot point to reference or slice type `{inner_ty}`"),
                                span,
                            ));
                        }
                        return Type::RawPtr {
                            mutable,
                            inner: Box::new(inner_ty),
                        };
                    }
                    ("String", "from_utf8") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`String::from_utf8` expects 1 `Bytes` (`Vec<UInt8>`) argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let expected_bytes = Type::Vec(Box::new(Type::Int(IntType::U8)));
                        let b_ty = self.check_expr(&args[0], Some(&expected_bytes));
                        self.require_same_type(
                            &expected_bytes,
                            &b_ty,
                            args[0].span,
                            "String::from_utf8 bytes",
                        );
                        return Type::Result(Box::new(Type::String), Box::new(Type::Error));
                    }
                    (ty_name, fn_name) if IntType::from_type_name(ty_name).is_some() => {
                        let dst = IntType::from_type_name(ty_name).unwrap();
                        if let Some(src_suf) = fn_name.strip_prefix("from_")
                            && let Some(src) = IntType::from_suffix_str(src_suf)
                        {
                            if args.len() != 1 {
                                self.diags.push(Diagnostic::error(
                                    "E0303",
                                    format!("`{ty_name}::{fn_name}` expects 1 argument"),
                                    span,
                                ));
                                return Type::Poison;
                            }
                            let a_ty = self.check_expr(&args[0], Some(&Type::Int(src)));
                            self.require_same_type(
                                &Type::Int(src),
                                &a_ty,
                                args[0].span,
                                &format!("{ty_name}::{fn_name} argument"),
                            );
                            if !dst.can_widen_losslessly_from(src) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0302",
                                        format!(
                                            "cannot losslessly convert `{}` into `{}` via `{ty_name}::{fn_name}`",
                                            src.as_str(),
                                            dst.as_str()
                                        ),
                                        span,
                                    )
                                    .with_help(format!(
                                        "use `{ty_name}::try_from_{src_suf}(x)` for range-checked conversion or `x.wrapping_to_{}()` for explicit modular truncation",
                                        dst.suffix_str()
                                    )),
                                );
                                return Type::Poison;
                            }
                            return Type::Int(dst);
                        }
                        if let Some(src_suf) = fn_name.strip_prefix("try_from_")
                            && let Some(src) = IntType::from_suffix_str(src_suf)
                        {
                            if args.len() != 1 {
                                self.diags.push(Diagnostic::error(
                                    "E0303",
                                    format!("`{ty_name}::{fn_name}` expects 1 argument"),
                                    span,
                                ));
                                return Type::Poison;
                            }
                            let a_ty = self.check_expr(&args[0], Some(&Type::Int(src)));
                            self.require_same_type(
                                &Type::Int(src),
                                &a_ty,
                                args[0].span,
                                &format!("{ty_name}::{fn_name} argument"),
                            );
                            return Type::Result(Box::new(Type::Int(dst)), Box::new(Type::Error));
                        }
                        if let Some(msig) = self
                            .out
                            .methods
                            .get(&(ty_name.to_string(), fn_name.to_string()))
                            .cloned()
                        {
                            if msig.receiver != MethodReceiver::Static {
                                self.diags.push(Diagnostic::error(
                                    "E0301",
                                    format!("`{ty_name}::{fn_name}` is an instance method"),
                                    span,
                                ));
                                return Type::Poison;
                            }
                            for (arg, expected_param) in args.iter().zip(msig.params.iter()) {
                                let actual = self.check_expr(arg, Some(expected_param));
                                self.require_same_type(
                                    expected_param,
                                    &actual,
                                    arg.span,
                                    "method argument",
                                );
                            }
                            return msig.return_type;
                        }
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("unknown associated function `{ty_name}::{fn_name}`"),
                            span,
                        ));
                        return Type::Poison;
                    }
                    ("Error", "from_code") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Error::from_code` expects 1 `Int64` argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let c_ty = self.check_expr(&args[0], Some(&Type::Int(IntType::I64)));
                        self.require_same_type(
                            &Type::Int(IntType::I64),
                            &c_ty,
                            args[0].span,
                            "Error::from_code status code",
                        );
                        return Type::Error;
                    }
                    ("Error", "task_cancelled" | "task_failed") => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`Error::{}` takes 0 arguments", segments[1].name),
                                span,
                            ));
                            return Type::Poison;
                        }
                        return Type::Error;
                    }
                    ("TaskGroup", "new" | "collect_all") => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`TaskGroup::{}` takes 0 arguments", segments[1].name),
                                span,
                            ));
                            return Type::Poison;
                        }
                        if let Some(arg0) = type_args.first() {
                            let elem = self.type_arg_as_type(arg0, span);
                            return Type::TaskGroup(Box::new(elem));
                        }
                        if let Some(Type::TaskGroup(elem)) = expected {
                            return Type::TaskGroup(elem.clone());
                        }
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            "cannot infer result type for `TaskGroup`; specify `TaskGroup::<Decimal>::new()` or annotate the variable type",
                            span,
                        ));
                        return Type::Poison;
                    }
                    ("Box", "new") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Box::new(value)` expects 1 argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let explicit_inner = type_args
                            .first()
                            .map(|a| self.type_arg_as_type(a, span));
                        let hint_inner = explicit_inner.clone().or_else(|| match expected {
                            Some(Type::Box(inner)) => Some(inner.as_ref().clone()),
                            _ => None,
                        });
                        let val_ty = self.check_expr(&args[0], hint_inner.as_ref());
                        let inner_ty = if let Some(exp) = explicit_inner {
                            self.require_same_type(&exp, &val_ty, args[0].span, "Box::new value");
                            exp
                        } else {
                            val_ty
                        };
                        if contains_ref_type(&inner_ty) {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0312",
                                    format!("`Box<{inner_ty}>` cannot store a reference or slice type"),
                                    args[0].span,
                                )
                                .with_help("store an owned value inside `Box<T>` instead of `&T`/`&mut T`/`&[T]`"),
                            );
                            return Type::Poison;
                        }
                        return Type::Box(Box::new(inner_ty));
                    }
                    ("HashSet", "new") => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`HashSet::new` takes 0 arguments",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let elem = if type_args.len() == 1 {
                            Some(self.type_arg_as_type(&type_args[0], span))
                        } else if type_args.is_empty() {
                            if let Some(Type::HashSet(e)) = expected {
                                Some(e.as_ref().clone())
                            } else {
                                None
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`HashSet::new` requires 1 type argument: `HashSet::<T>::new()`",
                                span,
                            ));
                            return Type::Poison;
                        };
                        if let Some(e) = elem {
                            if !is_valid_hashmap_key(&e) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0313",
                                        format!(
                                            "type `{e}` cannot be used as a `HashSet` element; supported types are `String`, fixed-width integers, `Bool`, and `Decimal`"
                                        ),
                                        span,
                                    )
                                    .with_help(
                                        "use `String`, an integer type, `Bool`, or `Decimal` as the set element type",
                                    ),
                                );
                                return Type::Poison;
                            }
                            return Type::HashSet(Box::new(e));
                        }
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            "cannot infer element type for `HashSet::new`; specify `HashSet::<String>::new()` or annotate the variable type",
                            span,
                        ));
                        return Type::Poison;
                    }
                    ("HashMap", "new") => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`HashMap::new` takes 0 arguments",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let kv = if type_args.len() == 2 {
                            Some((
                                self.type_arg_as_type(&type_args[0], span),
                                self.type_arg_as_type(&type_args[1], span),
                            ))
                        } else if type_args.is_empty() {
                            if let Some(Type::HashMap(k, v)) = expected {
                                Some((k.as_ref().clone(), v.as_ref().clone()))
                            } else {
                                None
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                "`HashMap::new` requires 2 type arguments: `HashMap::<K, V>::new()`",
                                span,
                            ));
                            return Type::Poison;
                        };
                        if let Some((k, v)) = kv {
                            if !is_valid_hashmap_key(&k) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0313",
                                        format!(
                                            "type `{k}` cannot be used as a `HashMap` key; supported key types are `String`, `Int64`, `Bool`, and `Decimal`"
                                        ),
                                        span,
                                    )
                                    .with_help(
                                        "use `String`, `Int64`, `Bool`, or `Decimal` as the map key type",
                                    ),
                                );
                                return Type::Poison;
                            }
                            return Type::HashMap(Box::new(k), Box::new(v));
                        }
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            "cannot infer key/value types for `HashMap::new`; specify `HashMap::<String, Decimal>::new()` or annotate the variable type",
                            span,
                        ));
                        return Type::Poison;
                    }
                    ("Vec", "new") => {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Vec::new` takes 0 arguments",
                                span,
                            ));
                            return Type::Poison;
                        }
                        if let Some(arg0) = type_args.first() {
                            let elem = self.type_arg_as_type(arg0, span);
                            return Type::Vec(Box::new(elem));
                        }
                        if let Some(Type::Vec(elem)) = expected {
                            return Type::Vec(elem.clone());
                        }
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            "cannot infer element type for `Vec::new`; specify `Vec::<Int64>::new()` or annotate the variable type",
                            span,
                        ));
                        return Type::Poison;
                    }
                    ("Percentage", "new") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Percentage::new` expects 1 `Decimal` argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let v = self.check_expr(&args[0], Some(&Type::Decimal));
                        self.require_same_type(&Type::Decimal, &v, args[0].span, "Percentage::new value");
                        return Type::Percentage;
                    }
                    ("DynamicMoney", "new") => {
                        if args.len() != 2 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`DynamicMoney::new` expects 2 arguments `(currency: String, amount: Decimal)`",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let cur = self.check_expr(&args[0], Some(&Type::String));
                        self.require_same_type(&Type::String, &cur, args[0].span, "DynamicMoney currency");
                        let amt = self.check_expr(&args[1], Some(&Type::Decimal));
                        self.require_same_type(&Type::Decimal, &amt, args[1].span, "DynamicMoney amount");
                        return Type::DynamicMoney;
                    }
                    ("Money", "new") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Money::new` expects 1 `Decimal` argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let amt = self.check_expr(&args[0], Some(&Type::Decimal));
                        self.require_same_type(&Type::Decimal, &amt, args[0].span, "Money::new amount");
                        let currency = type_args
                            .first()
                            .and_then(extract_currency_arg)
                            .or_else(|| match expected {
                                Some(Type::Money(c)) => Some(c.clone()),
                                _ => None,
                            });
                        if let Some(c) = currency {
                            return Type::Money(c);
                        }
                        self.diags.push(Diagnostic::error(
                            "E0306",
                            "cannot infer currency for `Money::new`; specify `Money::<USD>::new(...)` or annotate the variable type",
                            span,
                        ));
                        return Type::Poison;
                    }
                    ("Rate", "new") => {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`Rate::new` expects 1 `Decimal` argument",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let amt = self.check_expr(&args[0], Some(&Type::Decimal));
                        self.require_same_type(&Type::Decimal, &amt, args[0].span, "Rate::new factor");
                        if type_args.len() == 2
                            && let (Some(from), Some(to)) = (
                                extract_currency_arg(&type_args[0]),
                                extract_currency_arg(&type_args[1]),
                            )
                        {
                            return Type::Rate { from, to };
                        }
                        if let Some(Type::Rate { from, to }) = expected {
                            return Type::Rate {
                                from: from.clone(),
                                to: to.clone(),
                            };
                        }
                        self.diags.push(Diagnostic::error(
                            "E0306",
                            "cannot infer currencies for `Rate::new`; specify `Rate::<USD, EUR>::new(...)`",
                            span,
                        ));
                        return Type::Poison;
                    }
                    _ => {
                        let resolved_type = if segments[0].name == "Self" {
                            self.current_self.clone()
                        } else {
                            Some(segments[0].name.clone())
                        };
                        // Payload enum variant constructor (`EnumName::Variant(a, b)`)
                        if let Some(ename) = &resolved_type
                            && let Some(einfo) = self.out.enums.get(ename).cloned()
                            && let Some((v_idx, vinfo)) = einfo
                                .variants
                                .iter()
                                .enumerate()
                                .find(|(_, v)| v.name == segments[1].name)
                        {
                            if args.len() != vinfo.fields.len() {
                                self.diags.push(Diagnostic::error(
                                    "E0303",
                                    format!(
                                        "enum variant `{ename}::{}` expects {} argument(s), found {}",
                                        vinfo.name,
                                        vinfo.fields.len(),
                                        args.len()
                                    ),
                                    span,
                                ));
                            }
                            for (arg, fty) in args.iter().zip(vinfo.fields.iter()) {
                                let actual = self.check_expr(arg, Some(fty));
                                self.require_same_type(fty, &actual, arg.span, "enum variant field");
                            }
                            self.out
                                .resolved_enum_variants
                                .insert(call_id, (ename.clone(), v_idx as u32));
                            return Type::Enum(ename.clone());
                        }
                        if let Some(tname) = resolved_type
                            && let Some(msig) = self
                                .out
                                .methods
                                .get(&(tname.clone(), segments[1].name.clone()))
                                .cloned()
                        {
                            if msig.receiver != MethodReceiver::Static {
                                self.diags.push(Diagnostic::error(
                                    "E0301",
                                    format!(
                                        "`{}::{}` is an instance method and requires a receiver (`obj.{}(...)`)",
                                        tname, segments[1].name, segments[1].name
                                    ),
                                    span,
                                ));
                                for a in args {
                                    let _ = self.check_expr(a, None);
                                }
                                return Type::Poison;
                            }
                            if args.len() != msig.params.len() {
                                self.diags.push(Diagnostic::error(
                                    "E0303",
                                    format!(
                                        "associated function `{}` expects {} argument(s), found {}",
                                        msig.canonical_name,
                                        msig.params.len(),
                                        args.len()
                                    ),
                                    span,
                                ));
                            }
                            for (arg, expected_param) in args.iter().zip(msig.params.iter()) {
                                let actual = self.check_expr(arg, Some(expected_param));
                                self.require_same_type(
                                    expected_param,
                                    &actual,
                                    arg.span,
                                    "associated function argument",
                                );
                            }
                            self.out
                                .resolved_methods
                                .insert(call_id, (msig.canonical_name, MethodReceiver::Static));
                            return msig.return_type;
                        }
                    }
                }
            }
        }

        let callee_ty = self.check_expr(callee, None);
        if let Type::Fn {
            params,
            return_type,
        } = callee_ty
        {
            if args.len() != params.len() {
                self.diags.push(Diagnostic::error(
                    "E0303",
                    format!(
                        "function value expects {} argument(s), found {}",
                        params.len(),
                        args.len()
                    ),
                    span,
                ));
            }
            for (arg, exp) in args.iter().zip(params.iter()) {
                let actual = self.check_expr(arg, Some(exp));
                self.require_same_type(exp, &actual, arg.span, "function value argument");
            }
            return *return_type;
        }
        for a in args {
            let _ = self.check_expr(a, None);
        }
        if !callee_ty.is_poison() {
            self.diags.push(Diagnostic::error(
                "E0301",
                format!("callee of type `{callee_ty}` is not a callable function"),
                callee.span,
            ));
        }
        Type::Poison
    }

    fn check_closure(
        &mut self,
        closure_id: NodeId,
        params: &[ClosureParam],
        return_type: Option<&TypeExpr>,
        body: &Expr,
        expected: Option<&Type>,
        span: Span,
    ) -> Type {
        // Reject capturing `&T` / `&mut T` / `&[T]` references in closures (prevents dangling escapes, E0312)
        if let Some(caps) = self.res.closure_captures.get(&closure_id) {
            for &cap_sym in caps {
                if let Some(cap_ty) = self.out.symbol_types.get(&cap_sym)
                    && contains_ref_type(cap_ty)
                {
                    let sym_name = &self.res.symbol(cap_sym).name;
                    self.diags.push(
                        Diagnostic::error(
                            "E0312",
                            format!(
                                "closure cannot capture reference variable `{sym_name}` of type `{cap_ty}`"
                            ),
                            span,
                        )
                        .with_help("capture an owned value or copy the referenced scalar before creating the closure"),
                    );
                }
            }
        }

        let (exp_params, exp_ret) = match expected {
            Some(Type::Fn {
                params: ep,
                return_type: er,
            }) => (Some(ep.as_slice()), Some(er.as_ref())),
            _ => (None, None),
        };

        let mut param_tys = Vec::with_capacity(params.len());
        for (idx, p) in params.iter().enumerate() {
            let p_ty = if let Some(te) = &p.ty {
                self.resolve_type_expr(te)
            } else if let Some(ep) = exp_params.and_then(|s| s.get(idx)) {
                ep.clone()
            } else {
                self.diags.push(
                    Diagnostic::error(
                        "E0301",
                        format!("cannot infer type for closure parameter `{}`", p.name.name),
                        p.span,
                    )
                    .with_help(format!(
                        "add an explicit parameter type annotation, e.g. `|{}: Int64| ...`",
                        p.name.name
                    )),
                );
                Type::Poison
            };
            if let Some(&sym_id) = self.res.node_symbols.get(&p.id) {
                self.out.symbol_types.insert(sym_id, p_ty.clone());
            }
            param_tys.push(p_ty);
        }

        let declared_ret = return_type.map(|t| self.resolve_type_expr(t));
        let body_hint = declared_ret.as_ref().or_else(|| {
            exp_ret.filter(|t| !t.is_poison())
        });

        let prev_ret = std::mem::replace(
            &mut self.current_return,
            body_hint.cloned().unwrap_or(Type::Unit),
        );
        let prev_loop = std::mem::replace(&mut self.loop_depth, 0);
        let body_ty = self.check_expr(body, body_hint);
        self.loop_depth = prev_loop;
        self.current_return = prev_ret;

        let final_ret = if let Some(dr) = declared_ret {
            if body_ty != Type::Never && !body_ty.is_poison() {
                self.require_same_type(&dr, &body_ty, body.span, "closure return value");
            }
            dr
        } else if let Some(er) = exp_ret.filter(|t| !t.is_poison()) {
            if body_ty != Type::Never && !body_ty.is_poison() {
                self.require_same_type(er, &body_ty, body.span, "closure return value");
            }
            er.clone()
        } else if body_ty == Type::Never {
            Type::Unit
        } else {
            body_ty
        };

        self.out
            .closure_types
            .insert(closure_id, (param_tys.clone(), final_ret.clone()));
        Type::Fn {
            params: param_tys,
            return_type: Box::new(final_ret),
        }
    }

    fn check_method_call(
        &mut self,
        call_id: NodeId,
        receiver: &Expr,
        method: &Ident,
        args: &[Expr],
        span: Span,
    ) -> Type {
        let recv_ty = self.check_expr(receiver, None);
        if recv_ty.is_poison() {
            for a in args {
                let _ = self.check_expr(a, None);
            }
            return Type::Poison;
        }

        // Inherent & trait methods defined in `impl Type` / `impl Trait for Type` (VELO-SPEC-010, VELO-SPEC-011, VELO-SPEC-015)
        let deref_nominal = match &recv_ty {
            Type::Ref { mutable, inner } => {
                type_impl_target_name(inner).map(|s| (s, Some(*mutable)))
            }
            other => type_impl_target_name(other).map(|s| (s, None)),
        };
        if let Some((sname, recv_ref_mut)) = deref_nominal
            && let Some(msig) = self
                .out
                .methods
                .get(&(sname.clone(), method.name.clone()))
                .cloned()
        {
            match msig.receiver {
                MethodReceiver::Static => {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!(
                            "`{}::{}` is an associated function, not an instance method",
                            sname, method.name
                        ),
                        method.span,
                    ));
                    for a in args {
                        let _ = self.check_expr(a, None);
                    }
                    return Type::Poison;
                }
                MethodReceiver::Value => {
                    if recv_ref_mut.is_some() {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!(
                                "method `{}::{}` takes `self` by value and cannot be called on a reference `{recv_ty}`",
                                sname, method.name
                            ),
                            method.span,
                        ));
                    }
                }
                MethodReceiver::Ref => {
                    // Valid on owned value, `&S`, or `&mut S`
                }
                MethodReceiver::RefMut => match recv_ref_mut {
                    Some(true) => {}
                    Some(false) => {
                        self.diags.push(Diagnostic::error(
                            "E0401",
                            format!(
                                "cannot call mutable method `{}` through immutable reference `{recv_ty}`",
                                method.name
                            ),
                            method.span,
                        ));
                    }
                    None => {
                        let is_mut = self.is_mutable_place(receiver);
                        if !is_mut {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0401",
                                    format!(
                                        "cannot call mutable method `{}` on immutable receiver",
                                        method.name
                                    ),
                                    receiver.span,
                                )
                                .with_help("declare the receiver variable as `let mut` or pass `&mut`"),
                            );
                        }
                    }
                },
            }

            let expected_args = &msig.params[1..];
            if args.len() != expected_args.len() {
                self.diags.push(Diagnostic::error(
                    "E0303",
                    format!(
                        "method `{}` expects {} argument(s), found {}",
                        msig.canonical_name,
                        expected_args.len(),
                        args.len()
                    ),
                    span,
                ));
            }
            for (arg, exp) in args.iter().zip(expected_args.iter()) {
                let actual = self.check_expr(arg, Some(exp));
                self.require_same_type(exp, &actual, arg.span, "method argument");
            }
            self.out
                .resolved_methods
                .insert(call_id, (msig.canonical_name, msig.receiver));
            return msig.return_type;
        }

        let (deref_recv, recv_mut_ref) = match &recv_ty {
            Type::Ref { mutable, inner } => (inner.as_ref(), Some(*mutable)),
            other => (other, None),
        };

        // `.clone()`: an independent copy (VELO-SPEC-047)
        if method.name == "clone" {
            if !args.is_empty() {
                self.diags.push(Diagnostic::error("E0303", "`.clone()` takes 0 arguments", span));
            }
            if !self.is_cloneable(deref_recv, &mut Vec::new()) {
                self.diags.push(Diagnostic::error(
                    "E0301",
                    format!("`{deref_recv}` cannot be cloned"),
                    span,
                ));
                return Type::Poison;
            }
            return deref_recv.clone();
        }

        // Vec<T>, &[T], and &mut [T] methods and functional combinators (VELO-SPEC-013, 016, 021)
        if let Type::Vec(elem_ty) | Type::Slice(elem_ty) | Type::MutSlice(elem_ty) = deref_recv {
            let is_vec = matches!(deref_recv, Type::Vec(_));
            let is_mut_slice = matches!(deref_recv, Type::MutSlice(_));
            let is_immut_slice = matches!(deref_recv, Type::Slice(_));
            let elem_ty = elem_ty.as_ref().clone();
            match method.name.as_str() {
                "len" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.len()` takes 0 arguments", span));
                    }
                    return Type::Int(IntType::I64);
                }
                "is_empty" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.is_empty()` takes 0 arguments", span));
                    }
                    return Type::Bool;
                }
                "as_slice" if is_vec || is_mut_slice => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.as_slice()` takes 0 arguments", span));
                    }
                    return Type::Slice(Box::new(elem_ty));
                }
                "as_mut_slice" if is_vec => {
                    let is_mut = match recv_mut_ref {
                        Some(true) => true,
                        Some(false) => false,
                        None => self.is_mutable_place(receiver),
                    };
                    if !is_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                "cannot create mutable slice `&mut [T]` from immutable `Vec`",
                                receiver.span,
                            )
                            .with_help("declare the vector as `let mut` or pass `&mut Vec<T>`"),
                        );
                    }
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.as_mut_slice()` takes 0 arguments", span));
                    }
                    return Type::MutSlice(Box::new(elem_ty));
                }
                "slice_mut" if is_vec => {
                    let is_mut = match recv_mut_ref {
                        Some(true) => true,
                        Some(false) => false,
                        None => self.is_mutable_place(receiver),
                    };
                    if !is_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                "cannot create mutable sub-slice `&mut [T]` from immutable `Vec`",
                                receiver.span,
                            )
                            .with_help("declare the vector as `let mut` or pass `&mut Vec<T>`"),
                        );
                    }
                    if args.len() != 2 {
                        self.diags.push(Diagnostic::error("E0303", "`.slice_mut(start, end)` expects 2 `Int64` arguments", span));
                        return Type::Poison;
                    }
                    let s_ty = self.check_expr(&args[0], Some(&Type::Int(IntType::I64)));
                    let e_ty = self.check_expr(&args[1], Some(&Type::Int(IntType::I64)));
                    self.require_same_type(&Type::Int(IntType::I64), &s_ty, args[0].span, "slice_mut start");
                    self.require_same_type(&Type::Int(IntType::I64), &e_ty, args[1].span, "slice_mut end");
                    return Type::MutSlice(Box::new(elem_ty));
                }
                "swap" => {
                    if is_immut_slice {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                "cannot call `.swap(i, j)` on immutable slice `&[T]`",
                                receiver.span,
                            )
                            .with_help("use a mutable slice `&mut [T]` or `let mut` vector"),
                        );
                    } else if is_vec {
                        let is_mut = match recv_mut_ref {
                            Some(true) => true,
                            Some(false) => false,
                            None => self.is_mutable_place(receiver),
                        };
                        if !is_mut {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0401",
                                    "cannot call mutable method `swap` on immutable `Vec`",
                                    receiver.span,
                                )
                                .with_help("declare the vector as `let mut` or pass `&mut Vec<T>`"),
                            );
                        }
                    }
                    if args.len() != 2 {
                        self.diags.push(Diagnostic::error("E0303", "`.swap(i, j)` expects 2 `Int64` arguments", span));
                        return Type::Poison;
                    }
                    let i_ty = self.check_expr(&args[0], Some(&Type::Int(IntType::I64)));
                    let j_ty = self.check_expr(&args[1], Some(&Type::Int(IntType::I64)));
                    self.require_same_type(&Type::Int(IntType::I64), &i_ty, args[0].span, "swap index i");
                    self.require_same_type(&Type::Int(IntType::I64), &j_ty, args[1].span, "swap index j");
                    return Type::Unit;
                }
                "get" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", "`.get(idx)` expects 1 argument", span));
                        return Type::Poison;
                    }
                    let idx_ty = self.check_expr(&args[0], Some(&Type::Int(IntType::I64)));
                    self.require_same_type(&Type::Int(IntType::I64), &idx_ty, args[0].span, "collection `.get` index");
                    return Type::Option(Box::new(elem_ty));
                }
                "as_ptr" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.as_ptr()` takes 0 arguments", span));
                    }
                    return Type::RawPtr {
                        mutable: false,
                        inner: Box::new(elem_ty),
                    };
                }
                "as_mut_ptr" => {
                    if !is_vec && !is_mut_slice {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                "cannot call `as_mut_ptr` on immutable slice `&[T]`",
                                receiver.span,
                            )
                            .with_help("use a mutable slice `&mut [T]` or `let mut` vector"),
                        );
                    } else if is_vec {
                        let is_mut = match recv_mut_ref {
                            Some(true) => true,
                            Some(false) => false,
                            None => self.is_mutable_place(receiver),
                        };
                        if !is_mut {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0401",
                                    "cannot call `as_mut_ptr` on immutable `Vec`",
                                    receiver.span,
                                )
                                .with_help("declare the vector as `let mut` or pass `&mut Vec<T>`"),
                            );
                        }
                    }
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.as_mut_ptr()` takes 0 arguments", span));
                    }
                    return Type::RawPtr {
                        mutable: true,
                        inner: Box::new(elem_ty),
                    };
                }
                "map" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", "`.map(f)` expects 1 argument", span));
                        return Type::Poison;
                    }
                    let hint = Type::Fn {
                        params: vec![elem_ty.clone()],
                        return_type: Box::new(Type::Poison),
                    };
                    let fn_ty = self.check_expr(&args[0], Some(&hint));
                    if let Type::Fn { params, return_type } = fn_ty {
                        if params.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                format!("`.map(f)` expects a 1-argument function, found {}", params.len()),
                                args[0].span,
                            ));
                        } else {
                            self.require_same_type(&elem_ty, &params[0], args[0].span, "`.map` function parameter");
                        }
                        return Type::Vec(return_type);
                    }
                    if !fn_ty.is_poison() {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("`.map(f)` expects a function `fn({elem_ty}) -> U`, found `{fn_ty}`"),
                            args[0].span,
                        ));
                    }
                    return Type::Poison;
                }
                "filter" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", "`.filter(pred)` expects 1 argument", span));
                        return Type::Poison;
                    }
                    let expected_fn = Type::Fn {
                        params: vec![elem_ty.clone()],
                        return_type: Box::new(Type::Bool),
                    };
                    let fn_ty = self.check_expr(&args[0], Some(&expected_fn));
                    self.require_same_type(&expected_fn, &fn_ty, args[0].span, "`.filter` predicate");
                    return Type::Vec(Box::new(elem_ty));
                }
                "fold" => {
                    if args.len() != 2 {
                        self.diags.push(Diagnostic::error("E0303", "`.fold(init, f)` expects 2 arguments", span));
                        return Type::Poison;
                    }
                    let acc_ty = self.check_expr(&args[0], None);
                    let expected_fn = Type::Fn {
                        params: vec![acc_ty.clone(), elem_ty.clone()],
                        return_type: Box::new(acc_ty.clone()),
                    };
                    let fn_ty = self.check_expr(&args[1], Some(&expected_fn));
                    self.require_same_type(&expected_fn, &fn_ty, args[1].span, "`.fold` accumulator function");
                    return acc_ty;
                }
                "push" | "pop" if is_vec => {
                    let is_mut = match recv_mut_ref {
                        Some(true) => true,
                        Some(false) => false,
                        None => self.is_mutable_place(receiver),
                    };
                    if !is_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                format!("cannot call mutable method `{}` on immutable `Vec`", method.name),
                                receiver.span,
                            )
                            .with_help("declare the vector as `let mut` or pass `&mut Vec<T>`"),
                        );
                    }
                    if method.name == "push" {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error("E0303", "`.push(val)` expects 1 argument", span));
                            return Type::Poison;
                        }
                        let v_ty = self.check_expr(&args[0], Some(&elem_ty));
                        self.require_same_type(&elem_ty, &v_ty, args[0].span, "Vec::push element");
                        return Type::Unit;
                    }
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.pop()` takes 0 arguments", span));
                    }
                    return Type::Option(Box::new(elem_ty));
                }
                _ => {}
            }
        }

        // Owned-Heap Box<T> methods (VELO-SPEC-021)
        if let Type::Box(inner_ty) = deref_recv {
            let inner_ty = inner_ty.as_ref().clone();
            match method.name.as_str() {
                "as_ref" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.as_ref()` takes 0 arguments", span));
                    }
                    return Type::Ref {
                        mutable: false,
                        inner: Box::new(inner_ty),
                    };
                }
                "as_mut" | "set" => {
                    let is_mut = match recv_mut_ref {
                        Some(true) => true,
                        Some(false) => false,
                        None => self.is_mutable_place(receiver),
                    };
                    if !is_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                format!("cannot call mutable method `{}` on immutable `Box`", method.name),
                                receiver.span,
                            )
                            .with_help("declare the box as `let mut` or pass `&mut Box<T>`"),
                        );
                    }
                    if method.name == "as_mut" {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error("E0303", "`.as_mut()` takes 0 arguments", span));
                        }
                        return Type::Ref {
                            mutable: true,
                            inner: Box::new(inner_ty),
                        };
                    }
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", "`.set(value)` expects 1 argument", span));
                        return Type::Poison;
                    }
                    let v_ty = self.check_expr(&args[0], Some(&inner_ty));
                    self.require_same_type(&inner_ty, &v_ty, args[0].span, "Box::set value");
                    return Type::Unit;
                }
                "into_inner" => {
                    if recv_mut_ref.is_some() {
                        self.diags.push(
                            Diagnostic::error(
                                "E0402",
                                "cannot call `.into_inner()` through a reference `&Box<T>`",
                                receiver.span,
                            )
                            .with_help("`.into_inner()` consumes an owned `Box<T>`; use `.as_ref()` to borrow instead"),
                        );
                    }
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.into_inner()` takes 0 arguments", span));
                    }
                    return inner_ty;
                }
                "as_ptr" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.as_ptr()` takes 0 arguments", span));
                    }
                    return Type::RawPtr {
                        mutable: false,
                        inner: Box::new(inner_ty),
                    };
                }
                "as_mut_ptr" => {
                    let is_mut = match recv_mut_ref {
                        Some(true) => true,
                        Some(false) => false,
                        None => self.is_mutable_place(receiver),
                    };
                    if !is_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                "cannot call `as_mut_ptr` on immutable `Box`",
                                receiver.span,
                            )
                            .with_help("declare the box as `let mut` or pass `&mut Box<T>`"),
                        );
                    }
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.as_mut_ptr()` takes 0 arguments", span));
                    }
                    return Type::RawPtr {
                        mutable: true,
                        inner: Box::new(inner_ty),
                    };
                }
                _ => {}
            }
        }

        // Raw pointer methods (`*const T` / `*mut T`, VELO-SPEC-023)
        if let Type::RawPtr { mutable, inner } = deref_recv {
            let ptr_mut = *mutable;
            let inner_ty = inner.as_ref().clone();
            match method.name.as_str() {
                "is_null" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.is_null()` takes 0 arguments", span));
                    }
                    return Type::Bool;
                }
                "as_const" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.as_const()` takes 0 arguments", span));
                    }
                    return Type::RawPtr {
                        mutable: false,
                        inner: Box::new(inner_ty),
                    };
                }
                "read" => {
                    if self.unsafe_depth == 0 {
                        self.diags.push(
                            Diagnostic::error(
                                "E0503",
                                "raw pointer `.read()` requires an `unsafe { ... }` block",
                                span,
                            )
                            .with_help("wrap raw pointer dereference in `unsafe { ... }` under `--profile systems` and `effects [sys.unsafe]`"),
                        );
                    }
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.read()` takes 0 arguments", span));
                    }
                    if !inner_ty.is_poison() && !self.is_type_copy_semantic(&inner_ty) {
                        self.diags.push(Diagnostic::error(
                            "E0402",
                            format!("cannot `.read()` non-Copy type `{inner_ty}` through a raw pointer"),
                            span,
                        ));
                    }
                    return inner_ty;
                }
                "write" => {
                    if self.unsafe_depth == 0 {
                        self.diags.push(
                            Diagnostic::error(
                                "E0503",
                                "raw pointer `.write(val)` requires an `unsafe { ... }` block",
                                span,
                            )
                            .with_help("wrap raw pointer write in `unsafe { ... }` under `--profile systems` and `effects [sys.unsafe]`"),
                        );
                    }
                    if !ptr_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                format!("cannot call `.write()` on immutable raw pointer `*const {inner_ty}`"),
                                receiver.span,
                            )
                            .with_help("use a mutable raw pointer `*mut T`"),
                        );
                    }
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", "`.write(val)` expects 1 argument", span));
                        return Type::Poison;
                    }
                    let vt = self.check_expr(&args[0], Some(&inner_ty));
                    self.require_same_type(&inner_ty, &vt, args[0].span, "raw pointer write value");
                    return Type::Unit;
                }
                "offset" | "add" | "sub" => {
                    if self.unsafe_depth == 0 {
                        self.diags.push(
                            Diagnostic::error(
                                "E0503",
                                format!("raw pointer `.{}()` requires an `unsafe {{ ... }}` block", method.name),
                                span,
                            )
                            .with_help("wrap raw pointer arithmetic in `unsafe { ... }` under `--profile systems` and `effects [sys.unsafe]`"),
                        );
                    }
                    let i64_ty = Type::Int(IntType::I64);
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}(n)` expects 1 `Int64` argument", method.name),
                            span,
                        ));
                        return Type::Poison;
                    }
                    let dt = self.check_expr(&args[0], Some(&i64_ty));
                    self.require_same_type(&i64_ty, &dt, args[0].span, "raw pointer offset");
                    return Type::RawPtr {
                        mutable: ptr_mut,
                        inner: Box::new(inner_ty),
                    };
                }
                _ => {}
            }
        }

        // Explicit deterministic `Arena` allocator methods (VELO-SPEC-023)
        if matches!(deref_recv, Type::Arena) {
            let check_arena_mut = |this: &mut Self, mname: &str| {
                let is_mut = match recv_mut_ref {
                    Some(true) => true,
                    Some(false) => false,
                    None => this.is_mutable_place(receiver),
                };
                if !is_mut {
                    this.diags.push(
                        Diagnostic::error(
                            "E0401",
                            format!("cannot call mutable method `{mname}` on immutable `Arena`"),
                            receiver.span,
                        )
                        .with_help("declare the arena as `let mut` or pass `&mut Arena`"),
                    );
                }
            };
            match method.name.as_str() {
                "capacity" | "used" | "remaining" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}()` takes 0 arguments", method.name),
                            span,
                        ));
                    }
                    return Type::Int(IntType::I64);
                }
                "reset" | "reset_zeroize" => {
                    check_arena_mut(self, &method.name);
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}()` takes 0 arguments", method.name),
                            span,
                        ));
                    }
                    return Type::Unit;
                }
                "alloc_bytes" | "alloc_raw" => {
                    check_arena_mut(self, &method.name);
                    let i64_ty = Type::Int(IntType::I64);
                    if args.len() != 2 {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}(size, align)` expects 2 `Int64` arguments", method.name),
                            span,
                        ));
                        return Type::Poison;
                    }
                    let st = self.check_expr(&args[0], Some(&i64_ty));
                    let at = self.check_expr(&args[1], Some(&i64_ty));
                    self.require_same_type(&i64_ty, &st, args[0].span, "Arena alloc size");
                    self.require_same_type(&i64_ty, &at, args[1].span, "Arena alloc align");
                    if method.name == "alloc_bytes" {
                        return Type::Result(
                            Box::new(Type::MutSlice(Box::new(Type::Int(IntType::U8)))),
                            Box::new(Type::Error),
                        );
                    }
                    return Type::Result(
                        Box::new(Type::RawPtr {
                            mutable: true,
                            inner: Box::new(Type::Int(IntType::U8)),
                        }),
                        Box::new(Type::Error),
                    );
                }
                _ => {}
            }
        }

        // Deterministic HashSet<T> methods (VELO-SPEC-021)
        if let Type::HashSet(elem_ty) = deref_recv {
            let elem_ty = elem_ty.as_ref().clone();
            match method.name.as_str() {
                "len" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.len()` takes 0 arguments", span));
                    }
                    return Type::Int(IntType::I64);
                }
                "is_empty" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.is_empty()` takes 0 arguments", span));
                    }
                    return Type::Bool;
                }
                "contains" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", "`.contains(val)` expects 1 argument", span));
                        return Type::Poison;
                    }
                    let got = self.check_expr(&args[0], Some(&elem_ty));
                    self.require_same_type(&elem_ty, &got, args[0].span, "HashSet::contains value");
                    return Type::Bool;
                }
                "to_vec" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.to_vec()` takes 0 arguments", span));
                    }
                    return Type::Vec(Box::new(elem_ty));
                }
                "insert" | "remove" => {
                    let is_mut = match recv_mut_ref {
                        Some(true) => true,
                        Some(false) => false,
                        None => self.is_mutable_place(receiver),
                    };
                    if !is_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                format!("cannot call mutable method `{}` on immutable `HashSet`", method.name),
                                receiver.span,
                            )
                            .with_help("declare the set as `let mut` or pass `&mut HashSet<T>`"),
                        );
                    }
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}(val)` expects 1 argument", method.name),
                            span,
                        ));
                        return Type::Poison;
                    }
                    let got = self.check_expr(&args[0], Some(&elem_ty));
                    self.require_same_type(&elem_ty, &got, args[0].span, "HashSet element");
                    return Type::Bool;
                }
                _ => {}
            }
        }

        // Deterministic HashMap<K, V> methods (VELO-SPEC-017)
        if let Type::HashMap(k_ty, v_ty) = deref_recv {
            let k_ty = k_ty.as_ref().clone();
            let v_ty = v_ty.as_ref().clone();
            match method.name.as_str() {
                "len" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.len()` takes 0 arguments", span));
                    }
                    return Type::Int(IntType::I64);
                }
                "is_empty" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.is_empty()` takes 0 arguments", span));
                    }
                    return Type::Bool;
                }
                "contains_key" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", "`.contains_key(key)` expects 1 argument", span));
                        return Type::Poison;
                    }
                    let got = self.check_expr(&args[0], Some(&k_ty));
                    self.require_same_type(&k_ty, &got, args[0].span, "HashMap::contains_key key");
                    return Type::Bool;
                }
                "get" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", "`.get(key)` expects 1 argument", span));
                        return Type::Poison;
                    }
                    let got = self.check_expr(&args[0], Some(&k_ty));
                    self.require_same_type(&k_ty, &got, args[0].span, "HashMap::get key");
                    return Type::Option(Box::new(v_ty));
                }
                "keys" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.keys()` takes 0 arguments", span));
                    }
                    return Type::Vec(Box::new(k_ty));
                }
                "values" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.values()` takes 0 arguments", span));
                    }
                    return Type::Vec(Box::new(v_ty));
                }
                "insert" | "remove" => {
                    let is_mut = match recv_mut_ref {
                        Some(true) => true,
                        Some(false) => false,
                        None => self.is_mutable_place(receiver),
                    };
                    if !is_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                format!(
                                    "cannot call mutable method `{}` on immutable `HashMap`",
                                    method.name
                                ),
                                receiver.span,
                            )
                            .with_help("declare the map as `let mut` or pass `&mut HashMap<K, V>`"),
                        );
                    }
                    if method.name == "insert" {
                        if args.len() != 2 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`.insert(key, value)` expects 2 arguments",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let gk = self.check_expr(&args[0], Some(&k_ty));
                        self.require_same_type(&k_ty, &gk, args[0].span, "HashMap::insert key");
                        let gv = self.check_expr(&args[1], Some(&v_ty));
                        self.require_same_type(&v_ty, &gv, args[1].span, "HashMap::insert value");
                        return Type::Unit;
                    }
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.remove(key)` expects 1 argument",
                            span,
                        ));
                        return Type::Poison;
                    }
                    let gk = self.check_expr(&args[0], Some(&k_ty));
                    self.require_same_type(&k_ty, &gk, args[0].span, "HashMap::remove key");
                    return Type::Option(Box::new(v_ty));
                }
                _ => {}
            }
        }

        // Error methods (`VELO-SPEC-018`)
        if *deref_recv == Type::Error && method.name == "code" {
            if !args.is_empty() {
                self.diags.push(Diagnostic::error("E0303", "`.code()` takes 0 arguments", span));
            }
            return Type::Int(IntType::I64);
        }

        // CancelToken methods (`VELO-SPEC-018`)
        if *deref_recv == Type::CancelToken {
            match method.name.as_str() {
                "is_cancelled" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.is_cancelled()` takes 0 arguments",
                            span,
                        ));
                    }
                    return Type::Bool;
                }
                "check" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.check()` takes 0 arguments",
                            span,
                        ));
                    }
                    return Type::Result(Box::new(Type::Unit), Box::new(Type::Error));
                }
                _ => {}
            }
        }

        // Structured Concurrency TaskGroup<T> methods (`VELO-SPEC-018`)
        if let Type::TaskGroup(res_ty) = deref_recv {
            let res_ty = res_ty.as_ref().clone();
            let expected_work = Type::Fn {
                params: vec![Type::CancelToken],
                return_type: Box::new(Type::Result(
                    Box::new(res_ty.clone()),
                    Box::new(Type::Error),
                )),
            };
            let expected_cleanup = Type::Fn {
                params: vec![],
                return_type: Box::new(Type::Result(
                    Box::new(Type::Unit),
                    Box::new(Type::Error),
                )),
            };
            match method.name.as_str() {
                "len" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.len()` takes 0 arguments", span));
                    }
                    return Type::Int(IntType::I64);
                }
                "spawn" | "spawn_with_cleanup" | "cancel" => {
                    let is_mut = match recv_mut_ref {
                        Some(true) => true,
                        Some(false) => false,
                        None => self.is_mutable_place(receiver),
                    };
                    if !is_mut {
                        self.diags.push(
                            Diagnostic::error(
                                "E0401",
                                format!(
                                    "cannot call mutable method `{}` on immutable `TaskGroup`",
                                    method.name
                                ),
                                receiver.span,
                            )
                            .with_help("declare the task group as `let mut` or pass `&mut TaskGroup<T>`"),
                        );
                    }
                    if method.name == "cancel" {
                        if !args.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`.cancel()` takes 0 arguments",
                                span,
                            ));
                        }
                        return Type::Unit;
                    }
                    if method.name == "spawn" {
                        if args.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0303",
                                "`.spawn(task)` expects 1 argument `fn(CancelToken) -> Result<T, Error>`",
                                span,
                            ));
                            return Type::Poison;
                        }
                        let ft = self.check_expr(&args[0], Some(&expected_work));
                        self.require_same_type(
                            &expected_work,
                            &ft,
                            args[0].span,
                            "TaskGroup::spawn task closure",
                        );
                        return Type::Unit;
                    }
                    if args.len() != 2 {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.spawn_with_cleanup(task, cleanup)` expects 2 arguments",
                            span,
                        ));
                        return Type::Poison;
                    }
                    let ft = self.check_expr(&args[0], Some(&expected_work));
                    self.require_same_type(
                        &expected_work,
                        &ft,
                        args[0].span,
                        "TaskGroup::spawn_with_cleanup task closure",
                    );
                    let ct = self.check_expr(&args[1], Some(&expected_cleanup));
                    self.require_same_type(
                        &expected_cleanup,
                        &ct,
                        args[1].span,
                        "TaskGroup::spawn_with_cleanup cleanup closure",
                    );
                    return Type::Unit;
                }
                "run" => {
                    if recv_mut_ref.is_some() {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            "cannot call `.run()` through a reference; `.run()` consumes ownership of the `TaskGroup`",
                            receiver.span,
                        ));
                    }
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.run()` takes 0 arguments", span));
                    }
                    return Type::TaskReport(Box::new(res_ty));
                }
                _ => {}
            }
        }

        // Structured Concurrency TaskReport<T> methods (`VELO-SPEC-018`)
        if let Type::TaskReport(res_ty) = deref_recv {
            let res_ty = res_ty.as_ref().clone();
            match method.name.as_str() {
                "is_ok" | "is_err" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}()` takes 0 arguments", method.name),
                            span,
                        ));
                    }
                    return Type::Bool;
                }
                "results" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.results()` takes 0 arguments",
                            span,
                        ));
                    }
                    return Type::Result(Box::new(Type::Vec(Box::new(res_ty))), Box::new(Type::Error));
                }
                "primary_error" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.primary_error()` takes 0 arguments",
                            span,
                        ));
                    }
                    return Type::Option(Box::new(Type::Error));
                }
                "secondary_errors" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.secondary_errors()` takes 0 arguments",
                            span,
                        ));
                    }
                    return Type::Vec(Box::new(Type::Error));
                }
                "completed_count" | "cancelled_count" | "cleanup_count" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}()` takes 0 arguments", method.name),
                            span,
                        ));
                    }
                    return Type::Int(IntType::I64);
                }
                "policy_name" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.policy_name()` takes 0 arguments",
                            span,
                        ));
                    }
                    return Type::String;
                }
                _ => {}
            }
        }

        // Dynamic String methods (VELO-SPEC-013, VELO-SPEC-017)
        if *deref_recv == Type::String {
            match method.name.as_str() {
                "len" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.len()` takes 0 arguments", span));
                    }
                    return Type::Int(IntType::I64);
                }
                "is_empty" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.is_empty()` takes 0 arguments", span));
                    }
                    return Type::Bool;
                }
                "contains" | "starts_with" | "ends_with" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}(sub)` expects 1 argument", method.name),
                            span,
                        ));
                        return Type::Poison;
                    }
                    let sub_ty = self.check_expr(&args[0], Some(&Type::String));
                    self.require_same_type(
                        &Type::String,
                        &sub_ty,
                        args[0].span,
                        "String pattern argument",
                    );
                    return Type::Bool;
                }
                "trim" | "to_upper" | "to_lower" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            format!("`.{}()` takes 0 arguments", method.name),
                            span,
                        ));
                    }
                    return Type::String;
                }
                "split" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.split(sep)` expects 1 `String` argument",
                            span,
                        ));
                        return Type::Poison;
                    }
                    let sep_ty = self.check_expr(&args[0], Some(&Type::String));
                    self.require_same_type(
                        &Type::String,
                        &sep_ty,
                        args[0].span,
                        "String::split separator",
                    );
                    return Type::Vec(Box::new(Type::String));
                }
                "as_bytes" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.as_bytes()` takes 0 arguments",
                            span,
                        ));
                    }
                    return Type::Vec(Box::new(Type::Int(IntType::U8)));
                }
                "byte_at" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0303",
                            "`.byte_at(index)` expects 1 `Int64` argument",
                            span,
                        ));
                        return Type::Poison;
                    }
                    let idx_ty = self.check_expr(&args[0], Some(&Type::Int(IntType::I64)));
                    self.require_same_type(
                        &Type::Int(IntType::I64),
                        &idx_ty,
                        args[0].span,
                        "String::byte_at index",
                    );
                    return Type::Option(Box::new(Type::Int(IntType::U8)));
                }
                _ => {}
            }
        }

        // `.to_string()`: same text as `print` (VELO-SPEC-043)
        if method.name == "to_string" && matches!(deref_recv, Type::Int(_) | Type::Bool | Type::Decimal) {
            if !args.is_empty() {
                self.diags.push(Diagnostic::error("E0303", "`.to_string()` takes 0 arguments", span));
            }
            return Type::String;
        }

        // Fixed-width integer methods (VELO-SPEC-020: wrapping_*, rotate_*, wrapping_to_*)
        if let Type::Int(it) = *deref_recv {
            let mname = method.name.as_str();
            if matches!(mname, "wrapping_add" | "wrapping_sub" | "wrapping_mul") {
                if args.len() != 1 {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        format!("`.{mname}(rhs)` expects 1 `{}` argument", it.as_str()),
                        span,
                    ));
                    return Type::Poison;
                }
                let r_ty = self.check_expr(&args[0], Some(&Type::Int(it)));
                self.require_same_type(&Type::Int(it), &r_ty, args[0].span, mname);
                return Type::Int(it);
            }
            if matches!(mname, "rotate_left" | "rotate_right") {
                if args.len() != 1 {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        format!("`.{mname}(bits)` expects 1 `UInt32` argument"),
                        span,
                    ));
                    return Type::Poison;
                }
                let n_ty = self.check_expr(&args[0], Some(&Type::Int(IntType::U32)));
                self.require_same_type(&Type::Int(IntType::U32), &n_ty, args[0].span, mname);
                return Type::Int(it);
            }
            if let Some(dst_suf) = mname.strip_prefix("wrapping_to_")
                && let Some(dst) = IntType::from_suffix_str(dst_suf)
            {
                if !args.is_empty() {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        format!("`.{mname}()` takes 0 arguments"),
                        span,
                    ));
                }
                return Type::Int(dst);
            }
        }

        // Percentage methods (VELO-SPEC-013)
        if *deref_recv == Type::Percentage {
            match method.name.as_str() {
                "value" | "as_ratio" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", format!("`.{}()` takes 0 arguments", method.name), span));
                    }
                    return Type::Decimal;
                }
                "of" => {
                    if args.len() != 3 {
                        self.diags.push(Diagnostic::error("E0303", "`.of(amount, scale, mode)` expects 3 arguments", span));
                        return Type::Poison;
                    }
                    let amt = self.check_expr(&args[0], Some(&Type::Decimal));
                    self.require_same_type(&Type::Decimal, &amt, args[0].span, "Percentage::of amount");
                    let sc = self.check_expr(&args[1], Some(&Type::Int(IntType::I64)));
                    if !matches!(sc, Type::Int(IntType::I64) | Type::Int(IntType::U8) | Type::Poison) {
                        self.diags.push(Diagnostic::error("E0301", format!("scale must be `Int64`, found `{sc}`"), args[1].span));
                    }
                    let mode = self.check_expr(&args[2], Some(&Type::RoundingMode));
                    self.require_same_type(&Type::RoundingMode, &mode, args[2].span, "rounding mode");
                    return Type::Result(Box::new(Type::Decimal), Box::new(Type::DecimalError));
                }
                _ => {}
            }
        }

        // DynamicMoney methods (VELO-SPEC-013)
        if *deref_recv == Type::DynamicMoney {
            match method.name.as_str() {
                "currency" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.currency()` takes 0 arguments", span));
                    }
                    return Type::String;
                }
                "amount" => {
                    if !args.is_empty() {
                        self.diags.push(Diagnostic::error("E0303", "`.amount()` takes 0 arguments", span));
                    }
                    return Type::Decimal;
                }
                "add" | "sub" => {
                    if args.len() != 1 {
                        self.diags.push(Diagnostic::error("E0303", format!("`.{}(other)` expects 1 argument", method.name), span));
                        return Type::Poison;
                    }
                    let other_ty = self.check_expr(&args[0], Some(&Type::DynamicMoney));
                    self.require_same_type(&Type::DynamicMoney, &other_ty, args[0].span, "DynamicMoney operand");
                    return Type::Result(Box::new(Type::DynamicMoney), Box::new(Type::DecimalError));
                }
                _ => {}
            }
        }

        match (&recv_ty, method.name.as_str()) {
            // Explicit discard method on Result<T, E> (VELO-ADR-004)
            (Type::Result(_, _), "discard") => {
                if !args.is_empty() {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.discard()` takes 0 arguments",
                        span,
                    ));
                }
                Type::Unit
            }
            (Type::Result(_, _), "is_ok" | "is_err") => {
                if !args.is_empty() {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        format!("`.{}()` takes 0 arguments", method.name),
                        span,
                    ));
                }
                Type::Bool
            }
            (Type::Result(ok, _), "unwrap") => {
                if !args.is_empty() {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.unwrap()` takes 0 arguments",
                        span,
                    ));
                }
                ok.as_ref().clone()
            }
            // First-class Option<T> methods (VELO-SPEC-011)
            (Type::Option(_), "is_some" | "is_none") => {
                if !args.is_empty() {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        format!("`.{}()` takes 0 arguments", method.name),
                        span,
                    ));
                }
                Type::Bool
            }
            (Type::Option(inner), "unwrap") => {
                if !args.is_empty() {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.unwrap()` takes 0 arguments",
                        span,
                    ));
                }
                inner.as_ref().clone()
            }
            (Type::Option(inner), "unwrap_or") => {
                if args.len() != 1 {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.unwrap_or(default)` expects 1 argument",
                        span,
                    ));
                    return Type::Poison;
                }
                let def_ty = self.check_expr(&args[0], Some(inner));
                self.require_same_type(inner, &def_ty, args[0].span, "unwrap_or default");
                inner.as_ref().clone()
            }
            // Exact decimal methods (VELO-SPEC-004)
            (Type::Decimal, "div_exact") => {
                if args.len() != 1 {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.div_exact(rhs)` expects 1 argument",
                        span,
                    ));
                    return Type::Poison;
                }
                let rhs_ty = self.check_expr(&args[0], Some(&Type::Decimal));
                self.require_same_type(&Type::Decimal, &rhs_ty, args[0].span, "div_exact divisor");
                Type::Result(Box::new(Type::Decimal), Box::new(Type::DecimalError))
            }
            (Type::Decimal, "div_round") => {
                if args.len() != 3 {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.div_round(rhs, scale, mode)` expects 3 arguments",
                        span,
                    ));
                    return Type::Poison;
                }
                let rhs_ty = self.check_expr(&args[0], Some(&Type::Decimal));
                self.require_same_type(&Type::Decimal, &rhs_ty, args[0].span, "div_round divisor");
                let scale_ty = self.check_expr(&args[1], Some(&Type::Int(IntType::I64)));
                if !matches!(scale_ty, Type::Int(IntType::I64) | Type::Int(IntType::U8) | Type::Poison) {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("scale argument must be `Int64` or `UInt8`, found `{scale_ty}`"),
                        args[1].span,
                    ));
                }
                let mode_ty = self.check_expr(&args[2], Some(&Type::RoundingMode));
                self.require_same_type(&Type::RoundingMode, &mode_ty, args[2].span, "rounding mode");
                Type::Result(Box::new(Type::Decimal), Box::new(Type::DecimalError))
            }
            (Type::Decimal, "round") => {
                if args.len() != 2 {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.round(scale, mode)` expects 2 arguments",
                        span,
                    ));
                    return Type::Poison;
                }
                let scale_ty = self.check_expr(&args[0], Some(&Type::Int(IntType::I64)));
                if !matches!(scale_ty, Type::Int(IntType::I64) | Type::Int(IntType::U8) | Type::Poison) {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("scale argument must be `Int64` or `UInt8`, found `{scale_ty}`"),
                        args[0].span,
                    ));
                }
                let mode_ty = self.check_expr(&args[1], Some(&Type::RoundingMode));
                self.require_same_type(&Type::RoundingMode, &mode_ty, args[1].span, "rounding mode");
                Type::Result(Box::new(Type::Decimal), Box::new(Type::DecimalError))
            }
            // Financial Money<C> methods
            (Type::Money(_), "amount") => {
                if !args.is_empty() {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.amount()` takes 0 arguments",
                        span,
                    ));
                }
                Type::Decimal
            }
            (Type::Money(from_cur), "convert") => {
                if args.len() != 3 {
                    self.diags.push(Diagnostic::error(
                        "E0303",
                        "`.convert(rate, scale, mode)` expects 3 arguments",
                        span,
                    ));
                    return Type::Poison;
                }
                let rate_ty = self.check_expr(&args[0], None);
                let scale_ty = self.check_expr(&args[1], Some(&Type::Int(IntType::I64)));
                if !matches!(scale_ty, Type::Int(IntType::I64) | Type::Int(IntType::U8) | Type::Poison) {
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("scale argument must be `Int64` or `UInt8`, found `{scale_ty}`"),
                        args[1].span,
                    ));
                }
                let mode_ty = self.check_expr(&args[2], Some(&Type::RoundingMode));
                self.require_same_type(&Type::RoundingMode, &mode_ty, args[2].span, "rounding mode");

                match rate_ty {
                    Type::Rate { from, to } => {
                        if from != *from_cur {
                            self.diags.push(Diagnostic::error(
                                "E0306",
                                format!(
                                    "cannot apply `Rate<{}, {}>` to `Money<{}>`",
                                    from.0, to.0, from_cur.0
                                ),
                                args[0].span,
                            ));
                            return Type::Poison;
                        }
                        Type::Result(Box::new(Type::Money(to)), Box::new(Type::DecimalError))
                    }
                    Type::Poison => Type::Poison,
                    other => {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("expected `Rate<{}, To>`, found `{other}`", from_cur.0),
                            args[0].span,
                        ));
                        Type::Poison
                    }
                }
            }
            _ => {
                for a in args {
                    let _ = self.check_expr(a, None);
                }
                self.diags.push(Diagnostic::error(
                    "E0301",
                    format!("no method `{}` found for type `{recv_ty}`", method.name),
                    method.span,
                ));
                Type::Poison
            }
        }
    }

    /// Whether `expr` names a place the program may change: a `let mut` variable or a `&mut`, and
    /// what they hold through fields and indexes.
    fn is_mutable_place(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Path { .. } => self.expr_root_symbol(expr).is_some_and(|(id, _)| {
                matches!(self.res.symbol(id).kind, SymbolKind::Local { mutable: true })
                    || matches!(self.out.symbol_types.get(&id), Some(Type::Ref { mutable: true, .. }))
            }),
            ExprKind::Field { receiver, .. } | ExprKind::TupleIndex { receiver, .. } => {
                let ty = self.out.expr_types.get(&receiver.id);
                // `let mut r = &s` lets `r` change, not what it points to.
                !matches!(ty, Some(Type::Ref { mutable: false, .. })) && self.is_mutable_place(receiver)
            }
            ExprKind::Index { receiver, .. } => match self.out.expr_types.get(&receiver.id) {
                Some(Type::MutSlice(_)) => self.expr_root_symbol(receiver).is_some(),
                Some(Type::Vec(_)) => self.is_mutable_place(receiver),
                Some(Type::Ref { mutable: true, inner }) => {
                    matches!(**inner, Type::Vec(_) | Type::MutSlice(_))
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn is_cloneable(&self, ty: &Type, seen: &mut Vec<String>) -> bool {
        match ty {
            Type::MutSlice(_) | Type::Arena | Type::TaskGroup(_) | Type::TaskReport(_) => false,
            Type::Ref { mutable, .. } => !mutable,
            Type::Vec(t) | Type::Box(t) | Type::HashSet(t) | Type::Option(t) => {
                self.is_cloneable(t, seen)
            }
            Type::HashMap(a, b) | Type::Result(a, b) => {
                self.is_cloneable(a, seen) && self.is_cloneable(b, seen)
            }
            Type::Tuple(ts) => ts.iter().all(|t| self.is_cloneable(t, seen)),
            Type::Struct(n) | Type::Enum(n) => {
                if seen.contains(n) {
                    return true;
                }
                seen.push(n.clone());
                let fields: Vec<Type> = match (self.out.structs.get(n), self.out.enums.get(n)) {
                    (Some(s), _) => s.fields.iter().map(|(_, t)| t.clone()).collect(),
                    (_, Some(e)) => e.variants.iter().flat_map(|v| v.fields.clone()).collect(),
                    _ => Vec::new(),
                };
                fields.iter().all(|t| self.is_cloneable(t, seen))
            }
            _ => true,
        }
    }

    fn expr_root_symbol(&self, expr: &Expr) -> Option<(SymbolId, bool)> {
        let mut cur = expr;
        let mut has_steps = false;
        loop {
            match &cur.kind {
                ExprKind::Path { segments, .. } if segments.len() == 1 => {
                    return self.res.node_symbols.get(&cur.id).map(|&id| (id, has_steps));
                }
                ExprKind::Field { receiver, .. }
                | ExprKind::TupleIndex { receiver, .. }
                | ExprKind::Index { receiver, .. } => {
                    has_steps = true;
                    cur = receiver;
                }
                _ => return None,
            }
        }
    }

    fn resolve_field_steps(&mut self, root_ty: &Type, steps: &[FieldStep]) -> Type {
        let mut cur = root_ty.clone();
        for step in steps {
            cur = match step {
                FieldStep::Named(field) => self.check_field_access(&cur, field),
                FieldStep::Index(idx, sp) => self.check_tuple_index(&cur, *idx, *sp),
            };
            if cur.is_poison() {
                return Type::Poison;
            }
        }
        cur
    }

    fn check_field_access(&mut self, recv_ty: &Type, field: &Ident) -> Type {
        let base = match recv_ty {
            Type::Ref { inner, .. } => inner.as_ref(),
            other => other,
        };
        match base {
            Type::Poison => Type::Poison,
            Type::Struct(sname) => {
                if let Some(info) = self.out.structs.get(sname) {
                    if let Some((_, fty)) = info.fields.iter().find(|(n, _)| n == &field.name) {
                        return fty.clone();
                    }
                    self.diags.push(Diagnostic::error(
                        "E0309",
                        format!("struct `{sname}` has no field named `{}`", field.name),
                        field.span,
                    ));
                }
                Type::Poison
            }
            other => {
                self.diags.push(Diagnostic::error(
                    "E0309",
                    format!("cannot access field `{}` on non-struct type `{other}`", field.name),
                    field.span,
                ));
                Type::Poison
            }
        }
    }

    fn check_tuple_index(&mut self, recv_ty: &Type, index: usize, index_span: Span) -> Type {
        let base = match recv_ty {
            Type::Ref { inner, .. } => inner.as_ref(),
            other => other,
        };
        match base {
            Type::Poison => Type::Poison,
            Type::Tuple(elems) => {
                if let Some(ty) = elems.get(index) {
                    ty.clone()
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0309",
                        format!(
                            "tuple index `.{index}` out of bounds for tuple of length {}",
                            elems.len()
                        ),
                        index_span,
                    ));
                    Type::Poison
                }
            }
            other => {
                self.diags.push(Diagnostic::error(
                    "E0309",
                    format!("cannot index `.{index}` on non-tuple type `{other}`"),
                    index_span,
                ));
                Type::Poison
            }
        }
    }

    fn check_struct_literal(
        &mut self,
        expr_id: NodeId,
        name: &Ident,
        fields: &[StructFieldInit],
        span: Span,
    ) -> Type {
        let resolved_name = if name.name == "Self" {
            match &self.current_self {
                Some(s) => s.clone(),
                None => {
                    self.diags.push(Diagnostic::error(
                        "E0203",
                        "`Self` is only valid inside an `impl` block",
                        name.span,
                    ));
                    for f in fields {
                        let _ = self.check_expr(&f.value, None);
                    }
                    return Type::Poison;
                }
            }
        } else {
            name.name.clone()
        };

        let Some(info) = self.out.structs.get(&resolved_name).cloned() else {
            if self.res.node_symbols.contains_key(&expr_id) {
                self.diags.push(Diagnostic::error(
                    "E0309",
                    format!("`{resolved_name}` is not a struct type"),
                    name.span,
                ));
            }
            for f in fields {
                let _ = self.check_expr(&f.value, None);
            }
            return Type::Poison;
        };

        self.out
            .resolved_structs
            .insert(expr_id, resolved_name.clone());

        let mut seen = HashSet::new();
        for init in fields {
            if !seen.insert(init.name.name.clone()) {
                self.diags.push(Diagnostic::error(
                    "E0309",
                    format!(
                        "duplicate field `{}` in `{resolved_name}` literal",
                        init.name.name
                    ),
                    init.name.span,
                ));
                let _ = self.check_expr(&init.value, None);
                continue;
            }
            if let Some((_, expected_ty)) = info.fields.iter().find(|(n, _)| n == &init.name.name) {
                let actual_ty = self.check_expr(&init.value, Some(expected_ty));
                self.require_same_type(expected_ty, &actual_ty, init.value.span, "struct field");
            } else {
                self.diags.push(Diagnostic::error(
                    "E0309",
                    format!("struct `{resolved_name}` has no field named `{}`", init.name.name),
                    init.name.span,
                ));
                let _ = self.check_expr(&init.value, None);
            }
        }

        for (req_name, _) in &info.fields {
            if !seen.contains(req_name) {
                self.diags.push(Diagnostic::error(
                    "E0309",
                    format!("missing field `{req_name}` in initializer of struct `{resolved_name}`"),
                    span,
                ));
            }
        }

        Type::Struct(resolved_name)
    }

    fn check_match(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        expected: Option<&Type>,
        span: Span,
    ) -> Type {
        let raw_scrut_ty = self.check_expr(scrutinee, None);
        let scrut_ty = match &raw_scrut_ty {
            Type::Ref { inner, .. } => inner.as_ref().clone(),
            other => other.clone(),
        };

        if arms.is_empty() {
            self.diags.push(Diagnostic::error(
                "E0310",
                format!("non-exhaustive `match` on `{scrut_ty}`: no match arms provided"),
                span,
            ));
            return Type::Poison;
        }

        let mut has_catch_all = false;
        let mut covered_variants: HashSet<u32> = HashSet::new();
        let mut covered_bools = [false; 2]; // [false, true]
        let mut covered_opt = [false; 2]; // [None, Some]
        let mut covered_res = [false; 2]; // [Ok, Err]
        let mut covered_ints: HashSet<i64> = HashSet::new();
        let mut covered_strs: HashSet<String> = HashSet::new();

        let mut unified_ty: Option<Type> = None;

        for arm in arms {
            if has_catch_all {
                self.diags.push(Diagnostic::warning(
                    "W0102",
                    "unreachable match arm: previous pattern already covers all remaining cases",
                    arm.pattern.span,
                ));
            }

            if !scrut_ty.is_poison() {
                match &arm.pattern.kind {
                    PatternKind::Wildcard => {
                        has_catch_all = true;
                    }
                    PatternKind::Binding(b) => {
                        if let Some(&sym_id) = self.res.node_symbols.get(&b.id) {
                            self.out.symbol_types.insert(sym_id, raw_scrut_ty.clone());
                        }
                        has_catch_all = true;
                    }
                    PatternKind::Bool(val) => {
                        if scrut_ty != Type::Bool {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("mismatched pattern: expected `{scrut_ty}`, found `Bool`"),
                                arm.pattern.span,
                            ));
                        } else {
                            let idx = usize::from(*val);
                            if covered_bools[idx] && !has_catch_all {
                                self.diags.push(Diagnostic::warning(
                                    "W0102",
                                    format!("unreachable match arm: `{val}` already covered"),
                                    arm.pattern.span,
                                ));
                            }
                            covered_bools[idx] = true;
                        }
                    }
                    PatternKind::Int(val) => {
                        if !scrut_ty.is_int() {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("mismatched pattern: expected `{scrut_ty}`, found integer literal"),
                                arm.pattern.span,
                            ));
                        } else if !covered_ints.insert(*val) && !has_catch_all {
                            self.diags.push(Diagnostic::warning(
                                "W0102",
                                format!("unreachable match arm: `{val}` already covered"),
                                arm.pattern.span,
                            ));
                        }
                    }
                    PatternKind::String(s) => {
                        if scrut_ty != Type::String {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("mismatched pattern: expected `{scrut_ty}`, found `String`"),
                                arm.pattern.span,
                            ));
                        } else if !covered_strs.insert(s.clone()) && !has_catch_all {
                            self.diags.push(Diagnostic::warning(
                                "W0102",
                                format!("unreachable match arm: {s:?} already covered"),
                                arm.pattern.span,
                            ));
                        }
                    }
                    PatternKind::None => {
                        if !matches!(scrut_ty, Type::Option(_)) {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("mismatched pattern: `None` requires `Option<T>`, found `{scrut_ty}`"),
                                arm.pattern.span,
                            ));
                        } else {
                            if covered_opt[0] && !has_catch_all {
                                self.diags.push(Diagnostic::warning(
                                    "W0102",
                                    "unreachable match arm: `None` already covered",
                                    arm.pattern.span,
                                ));
                            }
                            covered_opt[0] = true;
                        }
                    }
                    PatternKind::Some(b) => {
                        if let Type::Option(inner) = &scrut_ty {
                            if let Some(&sym_id) = self.res.node_symbols.get(&b.id) {
                                self.out.symbol_types.insert(sym_id, inner.as_ref().clone());
                            }
                            if covered_opt[1] && !has_catch_all {
                                self.diags.push(Diagnostic::warning(
                                    "W0102",
                                    "unreachable match arm: `Some(...)` already covered",
                                    arm.pattern.span,
                                ));
                            }
                            covered_opt[1] = true;
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("mismatched pattern: `Some(...)` requires `Option<T>`, found `{scrut_ty}`"),
                                arm.pattern.span,
                            ));
                        }
                    }
                    PatternKind::Ok(b) => {
                        if let Type::Result(ok, _) = &scrut_ty {
                            if let Some(&sym_id) = self.res.node_symbols.get(&b.id) {
                                self.out.symbol_types.insert(sym_id, ok.as_ref().clone());
                            }
                            if covered_res[0] && !has_catch_all {
                                self.diags.push(Diagnostic::warning(
                                    "W0102",
                                    "unreachable match arm: `Ok(...)` already covered",
                                    arm.pattern.span,
                                ));
                            }
                            covered_res[0] = true;
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("mismatched pattern: `Ok(...)` requires `Result<T, E>`, found `{scrut_ty}`"),
                                arm.pattern.span,
                            ));
                        }
                    }
                    PatternKind::Err(b) => {
                        if let Type::Result(_, err) = &scrut_ty {
                            if let Some(&sym_id) = self.res.node_symbols.get(&b.id) {
                                self.out.symbol_types.insert(sym_id, err.as_ref().clone());
                            }
                            if covered_res[1] && !has_catch_all {
                                self.diags.push(Diagnostic::warning(
                                    "W0102",
                                    "unreachable match arm: `Err(...)` already covered",
                                    arm.pattern.span,
                                ));
                            }
                            covered_res[1] = true;
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!("mismatched pattern: `Err(...)` requires `Result<T, E>`, found `{scrut_ty}`"),
                                arm.pattern.span,
                            ));
                        }
                    }
                    PatternKind::Variant {
                        enum_name,
                        variant,
                        bindings,
                        ..
                    } => {
                        let resolved_ename = if enum_name.name == "Self" {
                            self.current_self.clone().unwrap_or_else(|| enum_name.name.clone())
                        } else {
                            enum_name.name.clone()
                        };
                        match &scrut_ty {
                            Type::Enum(expected_enum) => {
                                if expected_enum != &resolved_ename {
                                    self.diags.push(Diagnostic::error(
                                        "E0301",
                                        format!(
                                            "mismatched pattern: expected enum `{expected_enum}`, found `{resolved_ename}`"
                                        ),
                                        enum_name.span,
                                    ));
                                } else if let Some(einfo) = self.out.enums.get(expected_enum).cloned() {
                                    if let Some((v_idx, vinfo)) = einfo
                                        .variants
                                        .iter()
                                        .enumerate()
                                        .find(|(_, v)| v.name == variant.name)
                                    {
                                        if bindings.len() != vinfo.fields.len() {
                                            self.diags.push(Diagnostic::error(
                                                "E0303",
                                                format!(
                                                    "pattern `{resolved_ename}::{}` expects {} binding(s), found {}",
                                                    vinfo.name,
                                                    vinfo.fields.len(),
                                                    bindings.len()
                                                ),
                                                arm.pattern.span,
                                            ));
                                        }
                                        for (b, fty) in bindings.iter().zip(vinfo.fields.iter()) {
                                            if let Some(&sym_id) = self.res.node_symbols.get(&b.id) {
                                                self.out.symbol_types.insert(sym_id, fty.clone());
                                            }
                                        }
                                        self.out.resolved_enum_variants.insert(
                                            arm.pattern.id,
                                            (resolved_ename.clone(), v_idx as u32),
                                        );
                                        if !covered_variants.insert(v_idx as u32) && !has_catch_all {
                                            self.diags.push(Diagnostic::warning(
                                                "W0102",
                                                format!(
                                                    "unreachable match arm: `{resolved_ename}::{}` already covered",
                                                    vinfo.name
                                                ),
                                                arm.pattern.span,
                                            ));
                                        }
                                    } else {
                                        self.diags.push(Diagnostic::error(
                                            "E0309",
                                            format!(
                                                "enum `{expected_enum}` has no variant named `{}`",
                                                variant.name
                                            ),
                                            variant.span,
                                        ));
                                    }
                                }
                            }
                            other => {
                                self.diags.push(Diagnostic::error(
                                    "E0301",
                                    format!(
                                        "mismatched pattern: variant `{resolved_ename}::{}` cannot match `{other}`",
                                        variant.name
                                    ),
                                    arm.pattern.span,
                                ));
                            }
                        }
                    }
                }
            }

            let arm_hint = expected.or(unified_ty.as_ref());
            let body_ty = self.check_expr(&arm.body, arm_hint);
            if body_ty != Type::Never && !body_ty.is_poison() {
                if let Some(prev) = &unified_ty {
                    self.require_same_type(prev, &body_ty, arm.body.span, "match arm");
                } else {
                    unified_ty = Some(body_ty);
                }
            }
        }

        // Exhaustiveness check (E0310)
        if !scrut_ty.is_poison() && !has_catch_all {
            match &scrut_ty {
                Type::Enum(ename) => {
                    if let Some(einfo) = self.out.enums.get(ename) {
                        let missing: Vec<&str> = einfo
                            .variants
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| !covered_variants.contains(&(*i as u32)))
                            .map(|(_, v)| v.name.as_str())
                            .collect();
                        if !missing.is_empty() {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0310",
                                    format!(
                                        "non-exhaustive `match` on enum `{ename}`: missing variant(s) {}",
                                        missing
                                            .iter()
                                            .map(|v| format!("`{ename}::{v}`"))
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    ),
                                    span,
                                )
                                .with_help("cover every variant explicitly or add a wildcard `_ => ...` arm"),
                            );
                        }
                    }
                }
                Type::Option(_) => {
                    let mut missing = Vec::new();
                    if !covered_opt[0] {
                        missing.push("`None`");
                    }
                    if !covered_opt[1] {
                        missing.push("`Some(_)`");
                    }
                    if !missing.is_empty() {
                        self.diags.push(
                            Diagnostic::error(
                                "E0310",
                                format!(
                                    "non-exhaustive `match` on `{scrut_ty}`: missing {}",
                                    missing.join(", ")
                                ),
                                span,
                            )
                            .with_help("handle both `Some(...)` and `None`, or add `_ => ...`"),
                        );
                    }
                }
                Type::Result(_, _) => {
                    let mut missing = Vec::new();
                    if !covered_res[0] {
                        missing.push("`Ok(_)`");
                    }
                    if !covered_res[1] {
                        missing.push("`Err(_)`");
                    }
                    if !missing.is_empty() {
                        self.diags.push(
                            Diagnostic::error(
                                "E0310",
                                format!(
                                    "non-exhaustive `match` on `{scrut_ty}`: missing {}",
                                    missing.join(", ")
                                ),
                                span,
                            )
                            .with_help("handle both `Ok(...)` and `Err(...)`, or add `_ => ...`"),
                        );
                    }
                }
                Type::Bool => {
                    if !(covered_bools[0] && covered_bools[1]) {
                        let miss = if !covered_bools[0] { "`false`" } else { "`true`" };
                        self.diags.push(
                            Diagnostic::error(
                                "E0310",
                                format!("non-exhaustive `match` on `Bool`: missing {miss}"),
                                span,
                            )
                            .with_help("cover both `true` and `false` or add `_ => ...`"),
                        );
                    }
                }
                _ => {
                    self.diags.push(
                        Diagnostic::error(
                            "E0310",
                            format!("non-exhaustive `match` on `{scrut_ty}`: open domain requires a wildcard `_` arm"),
                            span,
                        )
                        .with_help("add a catch-all `_ => ...` arm"),
                    );
                }
            }
        }

        unified_ty.unwrap_or(Type::Never)
    }

    fn require_same_type(&mut self, expected: &Type, actual: &Type, span: Span, context: &str) {
        if expected.is_poison() || actual.is_poison() || *actual == Type::Never {
            return;
        }
        if expected != actual {
            let is_numeric_mismatch = (expected.is_int()
                || expected.is_numeric_decimal()
                || expected.is_float())
                && (actual.is_int() || actual.is_numeric_decimal() || actual.is_float());
            let code = if is_numeric_mismatch { "E0302" } else { "E0301" };
            self.diags.push(Diagnostic::error(
                code,
                format!("mismatched types in {context}: expected `{expected}`, found `{actual}`"),
                span,
            ));
        }
    }

    fn resolve_self_name(&self, sname: &str) -> Type {
        if sname == "__TRAIT_SELF__" {
            return Type::Named("Self".to_string());
        }
        if self.out.enums.contains_key(sname) {
            Type::Enum(sname.to_string())
        } else if self.out.structs.contains_key(sname) {
            Type::Struct(sname.to_string())
        } else if let Some(bt) = builtin_type_from_name(sname) {
            bt
        } else {
            Type::Struct(sname.to_string())
        }
    }

    fn is_type_copy_semantic(&self, ty: &Type) -> bool {
        match ty {
            Type::Unit
            | Type::Never
            | Type::Bool
            | Type::Int(_)
            | Type::Decimal
            | Type::DecimalFixed { .. }
            | Type::BigDecimal
            | Type::Float32
            | Type::Float64
            | Type::Money(_)
            | Type::Percentage
            | Type::Rate { .. }
            | Type::RoundingMode
            | Type::DecimalError
            | Type::Error
            | Type::CancelToken
            | Type::Slice(_)
            | Type::RawPtr { .. }
            | Type::Fn { .. }
            | Type::Poison => true,
            Type::Ref { mutable, .. } => !mutable,
            Type::String
            | Type::DynamicMoney
            | Type::Vec(_)
            | Type::Box(_)
            | Type::MutSlice(_)
            | Type::HashMap(_, _)
            | Type::HashSet(_)
            | Type::Arena
            | Type::TaskGroup(_)
            | Type::TaskReport(_)
            | Type::Named(_) => false,
            Type::Option(inner) => self.is_type_copy_semantic(inner),
            Type::Result(ok, err) => {
                self.is_type_copy_semantic(ok) && self.is_type_copy_semantic(err)
            }
            Type::Tuple(elems) => elems.iter().all(|e| self.is_type_copy_semantic(e)),
            Type::Struct(s) => self
                .out
                .structs
                .get(s)
                .is_some_and(|info| info.fields.iter().all(|(_, f)| self.is_type_copy_semantic(f))),
            Type::Enum(e) => self.out.enums.get(e).is_some_and(|info| {
                info.variants
                    .iter()
                    .all(|v| v.fields.iter().all(|f| self.is_type_copy_semantic(f)))
            }),
        }
    }
}

fn builtin_type_from_name(name: &str) -> Option<Type> {
    match name {
        "Unit" => Some(Type::Unit),
        "Bool" => Some(Type::Bool),
        "String" => Some(Type::String),
        "Bytes" => Some(Type::Vec(Box::new(Type::Int(IntType::U8)))),
        "Int8" => Some(Type::Int(IntType::I8)),
        "Int16" => Some(Type::Int(IntType::I16)),
        "Int32" => Some(Type::Int(IntType::I32)),
        "Int64" => Some(Type::Int(IntType::I64)),
        "UInt8" => Some(Type::Int(IntType::U8)),
        "UInt16" => Some(Type::Int(IntType::U16)),
        "UInt32" => Some(Type::Int(IntType::U32)),
        "UInt64" => Some(Type::Int(IntType::U64)),
        "Float32" => Some(Type::Float32),
        "Float64" => Some(Type::Float64),
        "Decimal" => Some(Type::Decimal),
        "Percentage" => Some(Type::Percentage),
        "DynamicMoney" => Some(Type::DynamicMoney),
        _ => None,
    }
}

fn type_impl_target_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Struct(s) | Type::Enum(s) => Some(s.clone()),
        Type::Unit => Some("Unit".to_string()),
        Type::Bool => Some("Bool".to_string()),
        Type::String => Some("String".to_string()),
        Type::Int(it) => Some(it.as_str().to_string()),
        Type::Float32 => Some("Float32".to_string()),
        Type::Float64 => Some("Float64".to_string()),
        Type::Decimal => Some("Decimal".to_string()),
        Type::Percentage => Some("Percentage".to_string()),
        Type::DynamicMoney => Some("DynamicMoney".to_string()),
        _ => None,
    }
}

fn substitute_self_type(ty: &Type, self_ty: &Type) -> Type {
    match ty {
        Type::Named(n) if n == "Self" => self_ty.clone(),
        Type::Ref { mutable, inner } => Type::Ref {
            mutable: *mutable,
            inner: Box::new(substitute_self_type(inner, self_ty)),
        },
        Type::Vec(e) => Type::Vec(Box::new(substitute_self_type(e, self_ty))),
        Type::Box(e) => Type::Box(Box::new(substitute_self_type(e, self_ty))),
        Type::Slice(e) => Type::Slice(Box::new(substitute_self_type(e, self_ty))),
        Type::MutSlice(e) => Type::MutSlice(Box::new(substitute_self_type(e, self_ty))),
        Type::TaskGroup(e) => Type::TaskGroup(Box::new(substitute_self_type(e, self_ty))),
        Type::TaskReport(e) => Type::TaskReport(Box::new(substitute_self_type(e, self_ty))),
        Type::HashMap(k, v) => Type::HashMap(
            Box::new(substitute_self_type(k, self_ty)),
            Box::new(substitute_self_type(v, self_ty)),
        ),
        Type::HashSet(e) => Type::HashSet(Box::new(substitute_self_type(e, self_ty))),
        Type::Option(e) => Type::Option(Box::new(substitute_self_type(e, self_ty))),
        Type::Result(ok, err) => Type::Result(
            Box::new(substitute_self_type(ok, self_ty)),
            Box::new(substitute_self_type(err, self_ty)),
        ),
        Type::Tuple(elems) => {
            Type::Tuple(elems.iter().map(|e| substitute_self_type(e, self_ty)).collect())
        }
        other => other.clone(),
    }
}

fn contains_ref_type(ty: &Type) -> bool {
    match ty {
        Type::Ref { .. } | Type::Slice(_) | Type::MutSlice(_) => true,
        Type::Tuple(elems) => elems.iter().any(contains_ref_type),
        Type::Vec(elem)
        | Type::Box(elem)
        | Type::RawPtr { inner: elem, .. }
        | Type::HashSet(elem)
        | Type::Option(elem)
        | Type::TaskGroup(elem)
        | Type::TaskReport(elem) => contains_ref_type(elem),
        Type::HashMap(k, v) => contains_ref_type(k) || contains_ref_type(v),
        Type::Result(ok, err) => contains_ref_type(ok) || contains_ref_type(err),
        _ => false,
    }
}

fn is_valid_hashmap_key(ty: &Type) -> bool {
    matches!(
        ty,
        Type::String | Type::Int(_) | Type::Bool | Type::Decimal | Type::Poison
    )
}

/// Strict Level-1 + Level-2 C-ABI boundary parameter/field types (VELO-SPEC-014, VELO-SPEC-019).
fn is_c_abi_param_type(
    ty: &Type,
    structs: &HashMap<String, StructInfo>,
    visiting: &mut HashSet<String>,
) -> bool {
    match ty {
        Type::Int(IntType::I64) | Type::Float64 | Type::Bool | Type::Decimal | Type::Poison => true,
        Type::Struct(name) => {
            if !visiting.insert(name.clone()) {
                return false;
            }
            let ok = structs.get(name).is_some_and(|info| {
                info.is_repr_c
                    && !info.fields.is_empty()
                    && info
                        .fields
                        .iter()
                        .all(|(_, ft)| is_c_abi_param_type(ft, structs, visiting))
            });
            visiting.remove(name);
            ok
        }
        _ => false,
    }
}

/// Strict Level-1 + Level-2 C-ABI boundary return types (VELO-SPEC-014, VELO-SPEC-019).
fn is_c_abi_return_type(
    ty: &Type,
    structs: &HashMap<String, StructInfo>,
    visiting: &mut HashSet<String>,
) -> bool {
    matches!(ty, Type::Unit) || is_c_abi_param_type(ty, structs, visiting)
}

fn extract_currency_arg(arg: &TypeArg) -> Option<CurrencySym> {
    if let TypeArg::Type(t) = arg
        && let TypeExprKind::Named { path, args } = &t.kind
        && path.len() == 1
        && args.is_empty()
    {
        return Some(CurrencySym(path[0].name.clone()));
    }
    None
}

fn map_ast_int_suffix(s: IntLitSuffix) -> IntType {
    match s {
        IntLitSuffix::I8 => IntType::I8,
        IntLitSuffix::I16 => IntType::I16,
        IntLitSuffix::I32 => IntType::I32,
        IntLitSuffix::I64 => IntType::I64,
        IntLitSuffix::U8 => IntType::U8,
        IntLitSuffix::U16 => IntType::U16,
        IntLitSuffix::U32 => IntType::U32,
        IntLitSuffix::U64 => IntType::U64,
    }
}

/// Types of the internal functions of the standard library that work in parts (VELO-SPEC-050).
fn sys_signature(name: &str) -> Option<(Vec<Type>, Type)> {
    let byte = || Box::new(Type::Int(IntType::U8));
    let bytes = || Type::Slice(byte());
    let int = || Type::Int(IntType::I64);
    let result = |t: Type| Type::Result(Box::new(t), Box::new(Type::Error));
    let vec = || Type::Vec(byte());
    let vec_mut = || Type::Ref { mutable: true, inner: Box::new(vec()) };
    Some(match name {
        "__velo_str_bytes" => (vec![Type::String], bytes()),
        "__velo_str_adopt" => (vec![vec()], result(Type::String)),
        "__velo_bytes_append" => (vec![vec_mut(), bytes()], Type::Unit),
        "__velo_bytes_zero" => (vec![int()], vec()),
        "__velo_bytes_clear" => (vec![vec_mut()], Type::Unit),
        "__velo_bytes_find" => (vec![bytes(), Type::Int(IntType::U8), int()], int()),
        "__velo_fs_open_read" => (vec![Type::String], result(int())),
        "__velo_fs_open_write" => (vec![Type::String, Type::Bool], result(int())),
        "__velo_fs_read" => (vec![int(), Type::MutSlice(byte())], result(int())),
        "__velo_fs_write" => (vec![int(), bytes()], result(Type::Unit)),
        "__velo_fs_close" => (vec![int()], result(Type::Unit)),
        "__velo_io_write" => (vec![bytes()], result(Type::Unit)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_diagnostics::DiagnosticPolicy;
    use velo_lexer::lex;
    use velo_parser::parse;
    use velo_resolve::resolve_program;
    use velo_span::FileId;

    fn run_check(src: &str, policy: DiagnosticPolicy) -> DiagnosticBag {
        let mut diags = DiagnosticBag::new(policy);
        let tokens = lex(FileId(0), src, &mut diags);
        let prog = parse(&tokens, &mut diags);
        let res = resolve_program(&prog, &mut diags);
        let _ = check_program(&prog, &res, &mut diags);
        diags
    }

    #[test]
    fn rejects_mutation_of_immutable_binding() {
        let d = run_check("fn main() -> Unit {\nlet x = 1\nx = 2\n}", DiagnosticPolicy::default());
        assert!(d.items().iter().any(|x| x.code == "E0401"));
    }

    #[test]
    fn rejects_implicit_int_and_decimal_float_conversions() {
        let d = run_check(
            "fn main() -> Unit {\nlet a: Int32 = 1\nlet b: Int64 = a\nlet c = 0.1 + 0.2f64\n}",
            DiagnosticPolicy::default(),
        );
        let e0302: Vec<_> = d.items().iter().filter(|x| x.code == "E0302").collect();
        assert_eq!(e0302.len(), 2);
    }

    #[test]
    fn rejects_currency_mismatch_at_compile_time() {
        let d = run_check(
            "fn main() -> Unit {\nlet a = Money::<USD>::new(10.00)\nlet b = Money::<EUR>::new(5.00)\nlet c = a + b\n}",
            DiagnosticPolicy::default(),
        );
        assert!(d.items().iter().any(|x| x.code == "E0306"));
    }

    #[test]
    fn rejects_bare_slash_on_decimal() {
        let d = run_check(
            "fn main() -> Unit {\nlet a = 1.0\nlet b = 3.0\nlet c = a / b\n}",
            DiagnosticPolicy::default(),
        );
        assert!(d.items().iter().any(|x| x.code == "E0305"));
    }

    #[test]
    fn warns_and_denies_unused_result_but_allows_explicit_discard() {
        let src = r#"
fn work() -> Result<Unit, Error> {
    return Ok(())
}
fn main() -> Unit {
    work()
    let _ = work()
    discard(work())
    work().discard()
}
"#;
        let d_warn = run_check(src, DiagnosticPolicy::default());
        assert_eq!(d_warn.warning_count(), 2);
        assert!(!d_warn.has_errors());

        let d_deny = run_check(
            src,
            DiagnosticPolicy {
                deny_unused_result: true,
                deny_warnings: false,
            },
        );
        assert_eq!(d_deny.error_count(), 2);
    }
}
