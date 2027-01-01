//! Compile-time Deterministic Monomorphizer & Trait-Bound Verifier
//! (`VELO-ADR-007`, `VELO-SPEC-015`, M12).
//!
//! Specializes generic `struct`, `enum`, `fn`, and `impl` / `impl Trait for Type`
//! templates into concrete nominal AST declarations with fresh globally unique
//! `NodeId`s prior to resolution, semantic checking, IR lowering, ownership,
//! effects, and dual-backend codegen (WASM/WASI + LLVM Native).

use std::collections::{HashMap, HashSet};
use velo_ast as ast;
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_span::Span;

const MAX_MONO_DEPTH: usize = 32;

/// Monomorphizes all reachable generic structs, enums, functions, and impls,
/// validating trait bounds (`E0323`), type-argument inference (`E0324`),
/// arity (`E0303`), and instantiation depth (`E0325`).
pub fn monomorphize_program(
    program: ast::Program,
    next_node_id: u32,
    diags: &mut DiagnosticBag,
) -> ast::Program {
    let mut mono = Monomorphizer::new(next_node_id, diags);
    mono.run(program)
}

struct Monomorphizer<'a> {
    next_id: u32,
    diags: &'a mut DiagnosticBag,

    // Generic templates
    generic_structs: HashMap<String, ast::StructDecl>,
    generic_enums: HashMap<String, ast::EnumDecl>,
    generic_fns: HashMap<String, ast::FunctionDecl>,
    generic_impls: Vec<ast::ImplDecl>,

    // Concrete metadata for inference & trait bound checking
    declared_traits: HashSet<String>,
    concrete_trait_impls: HashSet<(String, String)>,
    concrete_fn_returns: HashMap<String, ast::TypeExpr>,
    concrete_struct_fields: HashMap<String, Vec<(String, ast::TypeExpr)>>,
    concrete_enum_variants: HashMap<String, Vec<(String, Vec<ast::TypeExpr>)>>,
    concrete_methods: HashMap<(String, String), ast::TypeExpr>,

    // Instantiation caches
    instantiated_structs: HashMap<(String, Vec<String>), String>,
    instantiated_enums: HashMap<(String, Vec<String>), String>,
    instantiated_fns: HashMap<(String, Vec<String>), String>,
    instantiated_impl_keys: HashSet<String>,
    mangled_to_origin: HashMap<String, (String, Vec<ast::TypeExpr>)>,

    emitted_items: Vec<ast::Item>,
}

impl<'a> Monomorphizer<'a> {
    fn new(next_id: u32, diags: &'a mut DiagnosticBag) -> Self {
        Self {
            next_id,
            diags,
            generic_structs: HashMap::new(),
            generic_enums: HashMap::new(),
            generic_fns: HashMap::new(),
            generic_impls: Vec::new(),
            declared_traits: HashSet::new(),
            concrete_trait_impls: HashSet::new(),
            concrete_fn_returns: HashMap::new(),
            concrete_struct_fields: HashMap::new(),
            concrete_enum_variants: HashMap::new(),
            concrete_methods: HashMap::new(),
            instantiated_structs: HashMap::new(),
            instantiated_enums: HashMap::new(),
            instantiated_fns: HashMap::new(),
            instantiated_impl_keys: HashSet::new(),
            mangled_to_origin: HashMap::new(),
            emitted_items: Vec::new(),
        }
    }

    fn alloc_id(&mut self) -> ast::NodeId {
        let id = ast::NodeId(self.next_id);
        self.next_id += 1;
        id
    }

    fn run(&mut self, program: ast::Program) -> ast::Program {
        let mut non_generic_items = Vec::new();

        // Pass 1: Partition generic templates from concrete items and index trait metadata
        for item in program.items {
            match item {
                ast::Item::Trait(tr) => {
                    self.declared_traits.insert(tr.name.name.clone());
                    non_generic_items.push(ast::Item::Trait(tr));
                }
                ast::Item::Struct(s) if !s.type_params.is_empty() => {
                    if s.is_repr_c {
                        self.diags.push(
                            Diagnostic::error(
                                "E0602",
                                format!(
                                    "`#[repr(C)]` struct `{}` cannot declare generic type parameters",
                                    s.name.name
                                ),
                                s.name.span,
                            )
                            .with_help(
                                "declare a concrete non-generic `#[repr(C)]` struct for C/WASM ABI boundaries",
                            ),
                        );
                    }
                    self.generic_structs.insert(s.name.name.clone(), s);
                }
                ast::Item::Enum(e) if !e.type_params.is_empty() => {
                    self.generic_enums.insert(e.name.name.clone(), e);
                }
                ast::Item::Function(f) if !f.type_params.is_empty() => {
                    self.generic_fns.insert(f.name.name.clone(), f);
                }
                ast::Item::Impl(imp)
                    if !imp.type_params.is_empty() || !imp.target_type_args.is_empty() =>
                {
                    self.generic_impls.push(imp);
                }
                other => {
                    match &other {
                        ast::Item::Function(f) => {
                            if let Some(rt) = &f.return_type {
                                self.concrete_fn_returns
                                    .insert(f.name.name.clone(), rt.clone());
                            }
                        }
                        ast::Item::Struct(s) => {
                            self.concrete_struct_fields.insert(
                                s.name.name.clone(),
                                s.fields
                                    .iter()
                                    .map(|f| (f.name.name.clone(), f.ty.clone()))
                                    .collect(),
                            );
                        }
                        ast::Item::Enum(e) => {
                            self.concrete_enum_variants.insert(
                                e.name.name.clone(),
                                e.variants
                                    .iter()
                                    .map(|v| (v.name.name.clone(), v.fields.clone()))
                                    .collect(),
                            );
                        }
                        ast::Item::Impl(imp) => {
                            if let Some(tr) = &imp.trait_name {
                                self.concrete_trait_impls
                                    .insert((imp.target.name.clone(), tr.name.clone()));
                            }
                            for m in &imp.methods {
                                if let Some(rt) = &m.return_type {
                                    self.concrete_methods.insert(
                                        (imp.target.name.clone(), m.name.name.clone()),
                                        rt.clone(),
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                    non_generic_items.push(other);
                }
            }
        }

        // Fast path: no generic templates in this program
        if self.generic_structs.is_empty()
            && self.generic_enums.is_empty()
            && self.generic_fns.is_empty()
            && self.generic_impls.is_empty()
        {
            return ast::Program {
                items: non_generic_items,
            };
        }

        // Validate that every trait referenced in generic type-parameter bounds exists (E0203)
        let mut bound_checks: Vec<(String, Span)> = Vec::new();
        for s in self.generic_structs.values() {
            for tp in &s.type_params {
                for b in &tp.bounds {
                    bound_checks.push((b.name.clone(), b.span));
                }
            }
        }
        for e in self.generic_enums.values() {
            for tp in &e.type_params {
                for b in &tp.bounds {
                    bound_checks.push((b.name.clone(), b.span));
                }
            }
        }
        for f in self.generic_fns.values() {
            for tp in &f.type_params {
                for b in &tp.bounds {
                    bound_checks.push((b.name.clone(), b.span));
                }
            }
        }
        for imp in &self.generic_impls {
            for tp in &imp.type_params {
                for b in &tp.bounds {
                    bound_checks.push((b.name.clone(), b.span));
                }
            }
            if let Some(tr) = &imp.trait_name {
                bound_checks.push((tr.name.clone(), tr.span));
            }
        }
        for (bname, bspan) in bound_checks {
            if !self.declared_traits.contains(&bname) {
                self.diags.push(Diagnostic::error(
                    "E0203",
                    format!("undefined trait `{bname}` in generic bound"),
                    bspan,
                ));
            }
        }

        // Pass 2: Rewrite all concrete items, triggering on-demand monomorphization
        let mut rewritten_concrete = Vec::with_capacity(non_generic_items.len());
        for item in non_generic_items {
            let new_item = self.rewrite_concrete_item(item, 0);
            rewritten_concrete.push(new_item);
        }

        // Place emitted monomorphized declarations cleanly alongside concrete items
        let mut final_items = Vec::with_capacity(rewritten_concrete.len() + self.emitted_items.len());
        final_items.append(&mut rewritten_concrete);
        final_items.append(&mut self.emitted_items);
        ast::Program { items: final_items }
    }

    fn rewrite_concrete_item(&mut self, item: ast::Item, depth: usize) -> ast::Item {
        match item {
            ast::Item::Struct(mut s) => {
                for f in &mut s.fields {
                    f.ty = self.rewrite_type_expr(f.ty.clone(), depth);
                }
                self.concrete_struct_fields.insert(
                    s.name.name.clone(),
                    s.fields
                        .iter()
                        .map(|f| (f.name.name.clone(), f.ty.clone()))
                        .collect(),
                );
                ast::Item::Struct(s)
            }
            ast::Item::Enum(mut e) => {
                for v in &mut e.variants {
                    v.fields = v
                        .fields
                        .drain(..)
                        .map(|t| self.rewrite_type_expr(t, depth))
                        .collect();
                }
                self.concrete_enum_variants.insert(
                    e.name.name.clone(),
                    e.variants
                        .iter()
                        .map(|v| (v.name.name.clone(), v.fields.clone()))
                        .collect(),
                );
                ast::Item::Enum(e)
            }
            ast::Item::Trait(mut tr) => {
                for m in &mut tr.methods {
                    for p in &mut m.params {
                        p.ty = self.rewrite_type_expr(p.ty.clone(), depth);
                    }
                    m.return_type = m
                        .return_type
                        .take()
                        .map(|t| self.rewrite_type_expr(t, depth));
                }
                ast::Item::Trait(tr)
            }
            ast::Item::Impl(mut imp) => {
                let target_name = imp.target.name.clone();
                let mut new_methods = Vec::with_capacity(imp.methods.len());
                for m in imp.methods {
                    new_methods.push(self.rewrite_concrete_fn(m, Some(&target_name), depth));
                }
                imp.methods = new_methods;
                ast::Item::Impl(imp)
            }
            ast::Item::Function(f) => ast::Item::Function(self.rewrite_concrete_fn(f, None, depth)),
            ast::Item::Const(mut c) => {
                c.ty = self.rewrite_type_expr(c.ty, depth);
                let mut env = HashMap::new();
                c.value = self.rewrite_expr(c.value, Some(&c.ty), &mut env, None, depth);
                ast::Item::Const(c)
            }
            ast::Item::TypeAlias(mut t) => {
                t.target = self.rewrite_type_expr(t.target, depth);
                ast::Item::TypeAlias(t)
            }
            other => other,
        }
    }

    fn rewrite_concrete_fn(
        &mut self,
        mut f: ast::FunctionDecl,
        self_type_name: Option<&str>,
        depth: usize,
    ) -> ast::FunctionDecl {
        let mut env: HashMap<String, ast::TypeExpr> = HashMap::new();
        for p in &mut f.params {
            p.ty = self.rewrite_type_expr(p.ty.clone(), depth);
            let resolved_p = if let Some(sname) = self_type_name {
                replace_self_in_type_expr(&p.ty, sname)
            } else {
                p.ty.clone()
            };
            env.insert(p.name.name.clone(), resolved_p);
        }
        f.return_type = f
            .return_type
            .take()
            .map(|t| self.rewrite_type_expr(t, depth));
        let ret_hint = f.return_type.as_ref().map(|rt| {
            if let Some(sname) = self_type_name {
                replace_self_in_type_expr(rt, sname)
            } else {
                rt.clone()
            }
        });
        f.body = self.rewrite_block(f.body, ret_hint.as_ref(), &mut env, self_type_name, depth);
        f
    }

    fn rewrite_type_expr(&mut self, mut te: ast::TypeExpr, depth: usize) -> ast::TypeExpr {
        te.kind = match te.kind {
            ast::TypeExprKind::Reference { mutable, inner } => ast::TypeExprKind::Reference {
                mutable,
                inner: Box::new(self.rewrite_type_expr(*inner, depth)),
            },
            ast::TypeExprKind::Slice(elem) => {
                ast::TypeExprKind::Slice(Box::new(self.rewrite_type_expr(*elem, depth)))
            }
            ast::TypeExprKind::MutSlice(elem) => {
                ast::TypeExprKind::MutSlice(Box::new(self.rewrite_type_expr(*elem, depth)))
            }
            ast::TypeExprKind::RawPtr { mutable, inner } => ast::TypeExprKind::RawPtr {
                mutable,
                inner: Box::new(self.rewrite_type_expr(*inner, depth)),
            },
            ast::TypeExprKind::Fn {
                params,
                return_type,
            } => ast::TypeExprKind::Fn {
                params: params
                    .into_iter()
                    .map(|p| self.rewrite_type_expr(p, depth))
                    .collect(),
                return_type: Box::new(self.rewrite_type_expr(*return_type, depth)),
            },
            ast::TypeExprKind::Tuple(elems) => ast::TypeExprKind::Tuple(
                elems
                    .into_iter()
                    .map(|e| self.rewrite_type_expr(e, depth))
                    .collect(),
            ),
            ast::TypeExprKind::Named { mut path, args } => {
                let rewritten_args: Vec<ast::TypeArg> = args
                    .into_iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => {
                            ast::TypeArg::Type(self.rewrite_type_expr(t, depth))
                        }
                        other => other,
                    })
                    .collect();
                if path.len() == 1 {
                    let base = path[0].name.clone();
                    let span = te.span;
                    if self.generic_structs.contains_key(&base) {
                        let ty_args = extract_type_args(&rewritten_args);
                        if let Some(mangled) =
                            self.instantiate_struct(&base, &ty_args, span, depth)
                        {
                            path[0].name = mangled;
                            return ast::TypeExpr {
                                id: te.id,
                                kind: ast::TypeExprKind::Named {
                                    path,
                                    args: Vec::new(),
                                },
                                span,
                            };
                        }
                    } else if self.generic_enums.contains_key(&base) {
                        let ty_args = extract_type_args(&rewritten_args);
                        if let Some(mangled) = self.instantiate_enum(&base, &ty_args, span, depth) {
                            path[0].name = mangled;
                            return ast::TypeExpr {
                                id: te.id,
                                kind: ast::TypeExprKind::Named {
                                    path,
                                    args: Vec::new(),
                                },
                                span,
                            };
                        }
                    }
                }
                ast::TypeExprKind::Named {
                    path,
                    args: rewritten_args,
                }
            }
        };
        te
    }

    fn check_bounds(
        &mut self,
        item_desc: &str,
        type_params: &[ast::TypeParam],
        concrete_args: &[ast::TypeExpr],
        use_span: Span,
        depth: usize,
    ) -> bool {
        let mut all_ok = true;
        for (tp, arg) in type_params.iter().zip(concrete_args.iter()) {
            for bound in &tp.bounds {
                if !self.declared_traits.contains(&bound.name) {
                    continue; // E0203 already emitted
                }
                if !self.type_implements_trait(arg, &bound.name, depth) {
                    all_ok = false;
                    self.diags.push(
                        Diagnostic::error(
                            "E0323",
                            format!(
                                "type `{}` does not implement required trait `{}` for type parameter `{}` in `{item_desc}`",
                                display_type_expr(arg),
                                bound.name,
                                tp.name.name
                            ),
                            use_span,
                        )
                        .with_help(format!(
                            "add `impl {} for {} {{ ... }}` to satisfy the trait bound",
                            bound.name,
                            display_type_expr(arg)
                        )),
                    );
                }
            }
        }
        all_ok
    }

    fn type_implements_trait(&self, ty: &ast::TypeExpr, trait_name: &str, depth: usize) -> bool {
        if depth > MAX_MONO_DEPTH {
            return false;
        }
        let Some(tname) = nominal_type_name(ty) else {
            return false;
        };
        if self
            .concrete_trait_impls
            .contains(&(tname.clone(), trait_name.to_string()))
        {
            return true;
        }
        // Check conditional/generic `impl<...> Trait for Base<...>`
        if let Some((base, concrete_args)) = self.mangled_to_origin.get(&tname) {
            for imp in &self.generic_impls {
                if imp.trait_name.as_ref().is_some_and(|tr| tr.name == trait_name)
                    && imp.target.name == *base
                    && let Some(subst) =
                        match_impl_target_args(&imp.type_params, &imp.target_type_args, concrete_args)
                {
                    let bounds_ok = imp.type_params.iter().all(|tp| {
                        let Some(mapped) = subst.get(&tp.name.name) else {
                            return false;
                        };
                        tp.bounds
                            .iter()
                            .all(|b| self.type_implements_trait(mapped, &b.name, depth + 1))
                    });
                    if bounds_ok {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn instantiate_struct(
        &mut self,
        base: &str,
        args: &[ast::TypeExpr],
        use_span: Span,
        depth: usize,
    ) -> Option<String> {
        let tmpl = self.generic_structs.get(base)?.clone();
        if args.len() != tmpl.type_params.len() {
            self.diags.push(Diagnostic::error(
                "E0303",
                format!(
                    "generic struct `{base}` expects {} type argument(s), found {}",
                    tmpl.type_params.len(),
                    args.len()
                ),
                use_span,
            ));
            return None;
        }
        if depth > MAX_MONO_DEPTH {
            self.diags.push(Diagnostic::error(
                "E0325",
                format!("maximum monomorphization depth exceeded while instantiating `{base}`"),
                use_span,
            ));
            return None;
        }
        let mangled_args: Vec<String> = args.iter().map(mangle_type_expr).collect();
        let key = (base.to_string(), mangled_args.clone());
        if let Some(existing) = self.instantiated_structs.get(&key) {
            return Some(existing.clone());
        }

        let _ = self.check_bounds(base, &tmpl.type_params, args, use_span, depth);
        let mangled = format!("{base}__{}", mangled_args.join("__"));
        self.instantiated_structs.insert(key, mangled.clone());
        self.mangled_to_origin
            .insert(mangled.clone(), (base.to_string(), args.to_vec()));

        let subst: HashMap<String, ast::TypeExpr> = tmpl
            .type_params
            .iter()
            .zip(args.iter())
            .map(|(tp, arg)| (tp.name.name.clone(), arg.clone()))
            .collect();

        let mut specialized = substitute_struct(tmpl, &subst, &mangled, &mut || self.alloc_id());
        for f in &mut specialized.fields {
            f.ty = self.rewrite_type_expr(f.ty.clone(), depth + 1);
        }
        self.concrete_struct_fields.insert(
            mangled.clone(),
            specialized
                .fields
                .iter()
                .map(|f| (f.name.name.clone(), f.ty.clone()))
                .collect(),
        );
        self.emitted_items.push(ast::Item::Struct(specialized));
        self.instantiate_impls_for(base, &mangled, args, depth + 1);
        Some(mangled)
    }

    fn instantiate_enum(
        &mut self,
        base: &str,
        args: &[ast::TypeExpr],
        use_span: Span,
        depth: usize,
    ) -> Option<String> {
        let tmpl = self.generic_enums.get(base)?.clone();
        if args.len() != tmpl.type_params.len() {
            self.diags.push(Diagnostic::error(
                "E0303",
                format!(
                    "generic enum `{base}` expects {} type argument(s), found {}",
                    tmpl.type_params.len(),
                    args.len()
                ),
                use_span,
            ));
            return None;
        }
        if depth > MAX_MONO_DEPTH {
            self.diags.push(Diagnostic::error(
                "E0325",
                format!("maximum monomorphization depth exceeded while instantiating `{base}`"),
                use_span,
            ));
            return None;
        }
        let mangled_args: Vec<String> = args.iter().map(mangle_type_expr).collect();
        let key = (base.to_string(), mangled_args.clone());
        if let Some(existing) = self.instantiated_enums.get(&key) {
            return Some(existing.clone());
        }

        let _ = self.check_bounds(base, &tmpl.type_params, args, use_span, depth);
        let mangled = format!("{base}__{}", mangled_args.join("__"));
        self.instantiated_enums.insert(key, mangled.clone());
        self.mangled_to_origin
            .insert(mangled.clone(), (base.to_string(), args.to_vec()));

        let subst: HashMap<String, ast::TypeExpr> = tmpl
            .type_params
            .iter()
            .zip(args.iter())
            .map(|(tp, arg)| (tp.name.name.clone(), arg.clone()))
            .collect();

        let mut specialized = substitute_enum(tmpl, &subst, &mangled, &mut || self.alloc_id());
        for v in &mut specialized.variants {
            v.fields = v
                .fields
                .drain(..)
                .map(|t| self.rewrite_type_expr(t, depth + 1))
                .collect();
        }
        self.concrete_enum_variants.insert(
            mangled.clone(),
            specialized
                .variants
                .iter()
                .map(|v| (v.name.name.clone(), v.fields.clone()))
                .collect(),
        );
        self.emitted_items.push(ast::Item::Enum(specialized));
        self.instantiate_impls_for(base, &mangled, args, depth + 1);
        Some(mangled)
    }

    fn instantiate_impls_for(
        &mut self,
        base: &str,
        mangled: &str,
        concrete_args: &[ast::TypeExpr],
        depth: usize,
    ) {
        let impls = self.generic_impls.clone();
        for (imp_idx, imp) in impls.into_iter().enumerate() {
            if imp.target.name != base {
                continue;
            }
            let Some(subst) = match_impl_target_args(
                &imp.type_params,
                &imp.target_type_args,
                concrete_args,
            ) else {
                continue;
            };

            // Conditional impl: only instantiate when all impl-level trait bounds hold
            let bounds_satisfied = imp.type_params.iter().all(|tp| {
                let Some(arg) = subst.get(&tp.name.name) else {
                    return false;
                };
                tp.bounds
                    .iter()
                    .all(|b| self.type_implements_trait(arg, &b.name, depth))
            });
            if !bounds_satisfied {
                continue;
            }

            let impl_key = format!("{imp_idx}::{mangled}");
            if !self.instantiated_impl_keys.insert(impl_key) {
                continue;
            }

            if let Some(tr) = &imp.trait_name {
                self.concrete_trait_impls
                    .insert((mangled.to_string(), tr.name.clone()));
            }

            let mut specialized = substitute_impl(imp, &subst, base, mangled, &mut || self.alloc_id());
            for m in &specialized.methods {
                if let Some(rt) = &m.return_type {
                    let concrete_rt = replace_self_in_type_expr(rt, mangled);
                    let concrete_rt = self.rewrite_type_expr(concrete_rt, depth);
                    self.concrete_methods
                        .insert((mangled.to_string(), m.name.name.clone()), concrete_rt);
                }
            }
            let mut rewritten_methods = Vec::with_capacity(specialized.methods.len());
            for m in specialized.methods {
                rewritten_methods.push(self.rewrite_concrete_fn(m, Some(mangled), depth));
            }
            specialized.methods = rewritten_methods;
            self.emitted_items.push(ast::Item::Impl(specialized));
        }
    }

    fn instantiate_fn(
        &mut self,
        base: &str,
        args: &[ast::TypeExpr],
        use_span: Span,
        depth: usize,
    ) -> Option<(String, Option<ast::TypeExpr>)> {
        let tmpl = self.generic_fns.get(base)?.clone();
        if args.len() != tmpl.type_params.len() {
            self.diags.push(Diagnostic::error(
                "E0303",
                format!(
                    "generic function `{base}` expects {} type argument(s), found {}",
                    tmpl.type_params.len(),
                    args.len()
                ),
                use_span,
            ));
            return None;
        }
        if depth > MAX_MONO_DEPTH {
            self.diags.push(Diagnostic::error(
                "E0325",
                format!("maximum monomorphization depth exceeded while instantiating `{base}`"),
                use_span,
            ));
            return None;
        }

        let mangled_args: Vec<String> = args.iter().map(mangle_type_expr).collect();
        let key = (base.to_string(), mangled_args.clone());
        if let Some(existing) = self.instantiated_fns.get(&key).cloned() {
            let ret = self.concrete_fn_returns.get(&existing).cloned();
            return Some((existing, ret));
        }

        let _ = self.check_bounds(base, &tmpl.type_params, args, use_span, depth);
        let mangled = format!("{base}__{}", mangled_args.join("__"));
        self.instantiated_fns.insert(key, mangled.clone());

        let subst: HashMap<String, ast::TypeExpr> = tmpl
            .type_params
            .iter()
            .zip(args.iter())
            .map(|(tp, arg)| (tp.name.name.clone(), arg.clone()))
            .collect();

        let specialized = substitute_fn(tmpl, &subst, &mangled, None, None, &mut || self.alloc_id());
        let ret_ty = specialized
            .return_type
            .as_ref()
            .map(|rt| self.rewrite_type_expr(rt.clone(), depth + 1));
        if let Some(rt) = &ret_ty {
            self.concrete_fn_returns.insert(mangled.clone(), rt.clone());
        }
        let specialized = self.rewrite_concrete_fn(specialized, None, depth + 1);
        self.emitted_items.push(ast::Item::Function(specialized));
        Some((mangled, ret_ty))
    }

    fn rewrite_block(
        &mut self,
        mut block: ast::Block,
        tail_hint: Option<&ast::TypeExpr>,
        env: &mut HashMap<String, ast::TypeExpr>,
        self_type_name: Option<&str>,
        depth: usize,
    ) -> ast::Block {
        let saved_env = env.clone();
        let mut new_stmts = Vec::with_capacity(block.stmts.len());
        for stmt in block.stmts {
            new_stmts.push(self.rewrite_stmt(stmt, env, self_type_name, depth));
        }
        block.stmts = new_stmts;
        block.tail = block.tail.take().map(|e| {
            Box::new(self.rewrite_expr(*e, tail_hint, env, self_type_name, depth))
        });
        *env = saved_env;
        block
    }

    fn rewrite_stmt(
        &mut self,
        mut stmt: ast::Stmt,
        env: &mut HashMap<String, ast::TypeExpr>,
        self_type_name: Option<&str>,
        depth: usize,
    ) -> ast::Stmt {
        stmt.kind = match stmt.kind {
            ast::StmtKind::Let {
                mutable,
                name,
                ty,
                init,
            } => {
                let ty = ty.map(|t| self.rewrite_type_expr(t, depth));
                let init = self.rewrite_expr(init, ty.as_ref(), env, self_type_name, depth);
                let inferred = ty
                    .clone()
                    .or_else(|| self.infer_expr_type(&init, env, self_type_name));
                if let (Some(id), Some(vty)) = (&name, inferred) {
                    env.insert(id.name.clone(), vty);
                }
                ast::StmtKind::Let {
                    mutable,
                    name,
                    ty,
                    init,
                }
            }
            ast::StmtKind::Assign { target, value } => {
                let target = match target {
                    ast::AssignTarget::Index { root, index } => ast::AssignTarget::Index {
                        root,
                        index: Box::new(self.rewrite_expr(*index, None, env, self_type_name, depth)),
                    },
                    other => other,
                };
                let value = self.rewrite_expr(value, None, env, self_type_name, depth);
                ast::StmtKind::Assign { target, value }
            }
            ast::StmtKind::Return(opt) => ast::StmtKind::Return(
                opt.map(|e| self.rewrite_expr(e, None, env, self_type_name, depth)),
            ),
            ast::StmtKind::Discard(e) => {
                ast::StmtKind::Discard(self.rewrite_expr(e, None, env, self_type_name, depth))
            }
            ast::StmtKind::Assert { cond, message } => ast::StmtKind::Assert {
                cond: self.rewrite_expr(cond, None, env, self_type_name, depth),
                message: message.map(|m| self.rewrite_expr(m, None, env, self_type_name, depth)),
            },
            ast::StmtKind::While { cond, body } => ast::StmtKind::While {
                cond: self.rewrite_expr(cond, None, env, self_type_name, depth),
                body: self.rewrite_block(body, None, env, self_type_name, depth),
            },
            ast::StmtKind::For { var, iter, body } => {
                let (iter, elem_ty) = match iter {
                    ast::ForIter::Range { start, end } => (
                        ast::ForIter::Range {
                            start: self.rewrite_expr(start, None, env, self_type_name, depth),
                            end: self.rewrite_expr(end, None, env, self_type_name, depth),
                        },
                        Some(simple_type_expr("Int64", var.span)),
                    ),
                    ast::ForIter::Collection(col) => {
                        let col = self.rewrite_expr(col, None, env, self_type_name, depth);
                        let col_ty = self.infer_expr_type(&col, env, self_type_name);
                        let elem = col_ty.and_then(|t| extract_vec_elem_type(&t));
                        (ast::ForIter::Collection(col), elem)
                    }
                };
                let saved = env.clone();
                if let Some(et) = elem_ty {
                    env.insert(var.name.clone(), et);
                }
                let body = self.rewrite_block(body, None, env, self_type_name, depth);
                *env = saved;
                ast::StmtKind::For { var, iter, body }
            }
            ast::StmtKind::Expr(e) => {
                ast::StmtKind::Expr(self.rewrite_expr(e, None, env, self_type_name, depth))
            }
            other @ (ast::StmtKind::Break | ast::StmtKind::Continue) => other,
        };
        stmt
    }

    fn rewrite_expr(
        &mut self,
        mut expr: ast::Expr,
        expected: Option<&ast::TypeExpr>,
        env: &mut HashMap<String, ast::TypeExpr>,
        self_type_name: Option<&str>,
        depth: usize,
    ) -> ast::Expr {
        let expr_span = expr.span;
        expr.kind = match expr.kind {
            ast::ExprKind::Unary { op, operand } => ast::ExprKind::Unary {
                op,
                operand: Box::new(self.rewrite_expr(*operand, None, env, self_type_name, depth)),
            },
            ast::ExprKind::Binary { op, lhs, rhs } => ast::ExprKind::Binary {
                op,
                lhs: Box::new(self.rewrite_expr(*lhs, None, env, self_type_name, depth)),
                rhs: Box::new(self.rewrite_expr(*rhs, None, env, self_type_name, depth)),
            },
            ast::ExprKind::Field { receiver, field } => ast::ExprKind::Field {
                receiver: Box::new(self.rewrite_expr(*receiver, None, env, self_type_name, depth)),
                field,
            },
            ast::ExprKind::TupleIndex {
                receiver,
                index,
                index_span,
            } => ast::ExprKind::TupleIndex {
                receiver: Box::new(self.rewrite_expr(*receiver, None, env, self_type_name, depth)),
                index,
                index_span,
            },
            ast::ExprKind::Tuple(elems) => ast::ExprKind::Tuple(
                elems
                    .into_iter()
                    .map(|e| self.rewrite_expr(e, None, env, self_type_name, depth))
                    .collect(),
            ),
            ast::ExprKind::ArrayLiteral(elems) => ast::ExprKind::ArrayLiteral(
                elems
                    .into_iter()
                    .map(|e| self.rewrite_expr(e, None, env, self_type_name, depth))
                    .collect(),
            ),
            ast::ExprKind::Index { receiver, index } => ast::ExprKind::Index {
                receiver: Box::new(self.rewrite_expr(*receiver, None, env, self_type_name, depth)),
                index: Box::new(self.rewrite_expr(*index, None, env, self_type_name, depth)),
            },
            ast::ExprKind::Slice {
                receiver,
                start,
                end,
            } => ast::ExprKind::Slice {
                receiver: Box::new(self.rewrite_expr(*receiver, None, env, self_type_name, depth)),
                start: Box::new(self.rewrite_expr(*start, None, env, self_type_name, depth)),
                end: Box::new(self.rewrite_expr(*end, None, env, self_type_name, depth)),
            },
            ast::ExprKind::Closure {
                mut params,
                return_type,
                body,
            } => {
                let saved = env.clone();
                for p in &mut params {
                    p.ty = p.ty.take().map(|t| self.rewrite_type_expr(t, depth));
                    if let Some(pt) = &p.ty {
                        env.insert(p.name.name.clone(), pt.clone());
                    }
                }
                let return_type = return_type.map(|t| self.rewrite_type_expr(t, depth));
                let body = Box::new(self.rewrite_expr(
                    *body,
                    return_type.as_ref(),
                    env,
                    self_type_name,
                    depth,
                ));
                *env = saved;
                ast::ExprKind::Closure {
                    params,
                    return_type,
                    body,
                }
            }
            ast::ExprKind::Cast { expr: inner, target } => ast::ExprKind::Cast {
                expr: Box::new(self.rewrite_expr(*inner, None, env, self_type_name, depth)),
                target: self.rewrite_type_expr(target, depth),
            },
            ast::ExprKind::Try(inner) => ast::ExprKind::Try(Box::new(self.rewrite_expr(
                *inner,
                None,
                env,
                self_type_name,
                depth,
            ))),
            ast::ExprKind::Block(b) => {
                ast::ExprKind::Block(self.rewrite_block(b, expected, env, self_type_name, depth))
            }
            ast::ExprKind::UnsafeBlock(b) => ast::ExprKind::UnsafeBlock(self.rewrite_block(
                b,
                expected,
                env,
                self_type_name,
                depth,
            )),
            ast::ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => ast::ExprKind::If {
                cond: Box::new(self.rewrite_expr(*cond, None, env, self_type_name, depth)),
                then_branch: self.rewrite_block(then_branch, expected, env, self_type_name, depth),
                else_branch: else_branch.map(|eb| {
                    Box::new(self.rewrite_expr(*eb, expected, env, self_type_name, depth))
                }),
            },
            ast::ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => ast::ExprKind::MethodCall {
                receiver: Box::new(self.rewrite_expr(*receiver, None, env, self_type_name, depth)),
                method,
                args: args
                    .into_iter()
                    .map(|a| self.rewrite_expr(a, None, env, self_type_name, depth))
                    .collect(),
            },
            ast::ExprKind::StructLiteral {
                mut name,
                type_args,
                fields,
            } => {
                let rewritten_type_args: Vec<ast::TypeArg> = type_args
                    .into_iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => {
                            ast::TypeArg::Type(self.rewrite_type_expr(t, depth))
                        }
                        other => other,
                    })
                    .collect();
                let fields: Vec<ast::StructFieldInit> = fields
                    .into_iter()
                    .map(|mut f| {
                        f.value = self.rewrite_expr(f.value, None, env, self_type_name, depth);
                        f
                    })
                    .collect();
                if self.generic_structs.contains_key(&name.name) {
                    let concrete_args = if !rewritten_type_args.is_empty() {
                        Some(extract_type_args(&rewritten_type_args))
                    } else if let Some(exp_ty) = expected
                        && let Some(ename) = nominal_type_name(exp_ty)
                        && let Some((orig, orig_args)) = self.mangled_to_origin.get(&ename)
                        && orig == &name.name
                    {
                        Some(orig_args.clone())
                    } else {
                        self.infer_struct_type_args(&name.name, &fields, env, self_type_name)
                    };
                    if let Some(cargs) = concrete_args {
                        if let Some(mangled) =
                            self.instantiate_struct(&name.name, &cargs, expr_span, depth)
                        {
                            name.name = mangled;
                        }
                    } else {
                        self.diags.push(
                            Diagnostic::error(
                                "E0324",
                                format!(
                                    "cannot infer type arguments for generic struct literal `{}`",
                                    name.name
                                ),
                                expr_span,
                            )
                            .with_help(format!(
                                "specify explicit type arguments, e.g. `{}::<...>{{ ... }}`",
                                name.name
                            )),
                        );
                    }
                    ast::ExprKind::StructLiteral {
                        name,
                        type_args: Vec::new(),
                        fields,
                    }
                } else {
                    ast::ExprKind::StructLiteral {
                        name,
                        type_args: rewritten_type_args,
                        fields,
                    }
                }
            }
            ast::ExprKind::Path {
                mut segments,
                type_args,
            } => {
                let rewritten_type_args: Vec<ast::TypeArg> = type_args
                    .into_iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => {
                            ast::TypeArg::Type(self.rewrite_type_expr(t, depth))
                        }
                        other => other,
                    })
                    .collect();
                // Unit generic enum variant (`Either::<String, Decimal>::UnitVar`) or expected type
                if segments.len() == 2 && self.generic_enums.contains_key(&segments[0].name) {
                    let cargs = if !rewritten_type_args.is_empty() {
                        Some(extract_type_args(&rewritten_type_args))
                    } else if let Some(exp_ty) = expected
                        && let Some(ename) = nominal_type_name(exp_ty)
                        && let Some((orig, orig_args)) = self.mangled_to_origin.get(&ename)
                        && orig == &segments[0].name
                    {
                        Some(orig_args.clone())
                    } else {
                        None
                    };
                    if let Some(cargs) = cargs
                        && let Some(mangled) =
                            self.instantiate_enum(&segments[0].name, &cargs, expr_span, depth)
                    {
                        segments[0].name = mangled;
                        return ast::Expr {
                            id: expr.id,
                            kind: ast::ExprKind::Path {
                                segments,
                                type_args: Vec::new(),
                            },
                            span: expr_span,
                        };
                    }
                }
                ast::ExprKind::Path {
                    segments,
                    type_args: rewritten_type_args,
                }
            }
            ast::ExprKind::Call { callee, args } => {
                let args: Vec<ast::Expr> = args
                    .into_iter()
                    .map(|a| self.rewrite_expr(a, None, env, self_type_name, depth))
                    .collect();
                if let ast::ExprKind::Path {
                    mut segments,
                    type_args,
                } = callee.kind
                {
                    let rewritten_type_args: Vec<ast::TypeArg> = type_args
                        .into_iter()
                        .map(|a| match a {
                            ast::TypeArg::Type(t) => {
                                ast::TypeArg::Type(self.rewrite_type_expr(t, depth))
                            }
                            other => other,
                        })
                        .collect();

                    // Case 1: Generic free function `foo::<T>(args)` or `foo(args)`
                    if segments.len() == 1 && self.generic_fns.contains_key(&segments[0].name) {
                        let base = segments[0].name.clone();
                        let explicit = extract_type_args(&rewritten_type_args);
                        let concrete_args = if !explicit.is_empty() {
                            Some(explicit)
                        } else {
                            self.infer_fn_type_args(&base, &args, expected, env, self_type_name)
                        };
                        if let Some(cargs) = concrete_args {
                            if let Some((mangled, _)) =
                                self.instantiate_fn(&base, &cargs, expr_span, depth)
                            {
                                segments[0].name = mangled;
                            }
                        } else {
                            self.diags.push(
                                Diagnostic::error(
                                    "E0324",
                                    format!(
                                        "cannot infer type argument(s) for generic function `{base}`"
                                    ),
                                    expr_span,
                                )
                                .with_help(format!(
                                    "specify explicit type arguments using turbofish, e.g. `{base}::<Int64>(...)`"
                                )),
                            );
                        }
                        return ast::Expr {
                            id: expr.id,
                            kind: ast::ExprKind::Call {
                                callee: Box::new(ast::Expr {
                                    id: callee.id,
                                    kind: ast::ExprKind::Path {
                                        segments,
                                        type_args: Vec::new(),
                                    },
                                    span: callee.span,
                                }),
                                args,
                            },
                            span: expr_span,
                        };
                    }

                    // Case 2: Generic struct associated fn `Pair::<A, B>::new(...)` or generic enum constructor `Either::<L, R>::Left(...)`
                    if segments.len() == 2 {
                        let base = segments[0].name.clone();
                        let explicit = extract_type_args(&rewritten_type_args);
                        if self.generic_structs.contains_key(&base) {
                            let cargs = if !explicit.is_empty() {
                                Some(explicit)
                            } else if let Some(exp_ty) = expected
                                && let Some(ename) = nominal_type_name(exp_ty)
                                && let Some((orig, orig_args)) = self.mangled_to_origin.get(&ename)
                                && orig == &base
                            {
                                Some(orig_args.clone())
                            } else {
                                None
                            };
                            if let Some(cargs) = cargs {
                                if let Some(mangled) =
                                    self.instantiate_struct(&base, &cargs, expr_span, depth)
                                {
                                    segments[0].name = mangled;
                                }
                            } else {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0324",
                                        format!(
                                            "cannot infer type arguments for `{base}::{}`",
                                            segments[1].name
                                        ),
                                        expr_span,
                                    )
                                    .with_help(format!(
                                        "specify explicit type arguments, e.g. `{base}::<...>::{}(...)`",
                                        segments[1].name
                                    )),
                                );
                            }
                            return ast::Expr {
                                id: expr.id,
                                kind: ast::ExprKind::Call {
                                    callee: Box::new(ast::Expr {
                                        id: callee.id,
                                        kind: ast::ExprKind::Path {
                                            segments,
                                            type_args: Vec::new(),
                                        },
                                        span: callee.span,
                                    }),
                                    args,
                                },
                                span: expr_span,
                            };
                        } else if self.generic_enums.contains_key(&base) {
                            let cargs = if !explicit.is_empty() {
                                Some(explicit)
                            } else if let Some(exp_ty) = expected
                                && let Some(ename) = nominal_type_name(exp_ty)
                                && let Some((orig, orig_args)) = self.mangled_to_origin.get(&ename)
                                && orig == &base
                            {
                                Some(orig_args.clone())
                            } else {
                                None
                            };
                            if let Some(cargs) = cargs {
                                if let Some(mangled) =
                                    self.instantiate_enum(&base, &cargs, expr_span, depth)
                                {
                                    segments[0].name = mangled;
                                }
                            } else {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E0324",
                                        format!(
                                            "cannot infer type arguments for generic enum variant `{base}::{}`",
                                            segments[1].name
                                        ),
                                        expr_span,
                                    )
                                    .with_help(format!(
                                        "specify explicit type arguments, e.g. `{base}::<...>::{}(...)`",
                                        segments[1].name
                                    )),
                                );
                            }
                            return ast::Expr {
                                id: expr.id,
                                kind: ast::ExprKind::Call {
                                    callee: Box::new(ast::Expr {
                                        id: callee.id,
                                        kind: ast::ExprKind::Path {
                                            segments,
                                            type_args: Vec::new(),
                                        },
                                        span: callee.span,
                                    }),
                                    args,
                                },
                                span: expr_span,
                            };
                        }
                    }

                    ast::ExprKind::Call {
                        callee: Box::new(ast::Expr {
                            id: callee.id,
                            kind: ast::ExprKind::Path {
                                segments,
                                type_args: rewritten_type_args,
                            },
                            span: callee.span,
                        }),
                        args,
                    }
                } else {
                    let callee = Box::new(self.rewrite_expr(*callee, None, env, self_type_name, depth));
                    ast::ExprKind::Call { callee, args }
                }
            }
            ast::ExprKind::Match { scrutinee, arms } => {
                let scrutinee =
                    Box::new(self.rewrite_expr(*scrutinee, None, env, self_type_name, depth));
                let scrut_ty = self.infer_expr_type(&scrutinee, env, self_type_name);
                let scrut_deref = scrut_ty.as_ref().map(deref_type_expr);
                let scrut_nominal = scrut_deref.and_then(nominal_type_name);
                let scrut_origin_base = scrut_nominal
                    .as_ref()
                    .and_then(|n| self.mangled_to_origin.get(n))
                    .map(|(b, _)| b.clone());

                let mut new_arms = Vec::with_capacity(arms.len());
                for mut arm in arms {
                    let saved = env.clone();
                    if let ast::PatternKind::Variant {
                        ref mut enum_name,
                        ref variant,
                        ref bindings,
                        ..
                    } = arm.pattern.kind
                    {
                        if let Some(mangled_enum) = &scrut_nominal
                            && (enum_name.name == "Self"
                                || scrut_origin_base
                                    .as_deref()
                                    .is_some_and(|b| b == enum_name.name))
                        {
                            enum_name.name = mangled_enum.clone();
                        }
                        // Bind enum variant payload types into local inference env
                        if let Some(variants) = self.concrete_enum_variants.get(&enum_name.name)
                            && let Some((_, field_tys)) =
                                variants.iter().find(|(vn, _)| vn == &variant.name)
                        {
                            for (b, fty) in bindings.iter().zip(field_tys.iter()) {
                                if let Some(id) = &b.name {
                                    env.insert(id.name.clone(), fty.clone());
                                }
                            }
                        }
                    } else if let ast::PatternKind::Some(ref b) = arm.pattern.kind
                        && let Some(id) = &b.name
                        && let Some(st) = scrut_deref
                        && let Some(inner) = extract_generic_single_arg(st, "Option")
                    {
                        env.insert(id.name.clone(), inner);
                    } else if let ast::PatternKind::Ok(ref b) = arm.pattern.kind
                        && let Some(id) = &b.name
                        && let Some(st) = scrut_deref
                        && let Some(ok_ty) = extract_generic_arg_at(st, "Result", 0)
                    {
                        env.insert(id.name.clone(), ok_ty);
                    }
                    arm.body = self.rewrite_expr(arm.body, expected, env, self_type_name, depth);
                    *env = saved;
                    new_arms.push(arm);
                }
                ast::ExprKind::Match {
                    scrutinee,
                    arms: new_arms,
                }
            }
            other @ (ast::ExprKind::Literal(_) | ast::ExprKind::Error) => other,
        };
        expr
    }

    fn infer_fn_type_args(
        &self,
        base: &str,
        args: &[ast::Expr],
        expected: Option<&ast::TypeExpr>,
        env: &HashMap<String, ast::TypeExpr>,
        self_type_name: Option<&str>,
    ) -> Option<Vec<ast::TypeExpr>> {
        let tmpl = self.generic_fns.get(base)?;
        let tp_names: HashSet<&str> = tmpl
            .type_params
            .iter()
            .map(|tp| tp.name.name.as_str())
            .collect();
        let mut bindings: HashMap<String, ast::TypeExpr> = HashMap::new();

        for (param, arg) in tmpl.params.iter().zip(args.iter()) {
            if let Some(arg_ty) = self.infer_expr_type(arg, env, self_type_name) {
                unify_type_expr(
                    &param.ty,
                    &arg_ty,
                    &tp_names,
                    &self.mangled_to_origin,
                    &mut bindings,
                );
            }
        }
        if let (Some(ret_tmpl), Some(exp)) = (&tmpl.return_type, expected) {
            unify_type_expr(
                ret_tmpl,
                exp,
                &tp_names,
                &self.mangled_to_origin,
                &mut bindings,
            );
        }

        let mut resolved = Vec::with_capacity(tmpl.type_params.len());
        for tp in &tmpl.type_params {
            resolved.push(bindings.get(&tp.name.name)?.clone());
        }
        Some(resolved)
    }

    fn infer_struct_type_args(
        &self,
        base: &str,
        fields: &[ast::StructFieldInit],
        env: &HashMap<String, ast::TypeExpr>,
        self_type_name: Option<&str>,
    ) -> Option<Vec<ast::TypeExpr>> {
        let tmpl = self.generic_structs.get(base)?;
        let tp_names: HashSet<&str> = tmpl
            .type_params
            .iter()
            .map(|tp| tp.name.name.as_str())
            .collect();
        let mut bindings: HashMap<String, ast::TypeExpr> = HashMap::new();

        for finit in fields {
            if let Some(fdecl) = tmpl.fields.iter().find(|f| f.name.name == finit.name.name)
                && let Some(val_ty) = self.infer_expr_type(&finit.value, env, self_type_name)
            {
                unify_type_expr(
                    &fdecl.ty,
                    &val_ty,
                    &tp_names,
                    &self.mangled_to_origin,
                    &mut bindings,
                );
            }
        }

        let mut resolved = Vec::with_capacity(tmpl.type_params.len());
        for tp in &tmpl.type_params {
            resolved.push(bindings.get(&tp.name.name)?.clone());
        }
        Some(resolved)
    }

    fn infer_expr_type(
        &self,
        expr: &ast::Expr,
        env: &HashMap<String, ast::TypeExpr>,
        self_type_name: Option<&str>,
    ) -> Option<ast::TypeExpr> {
        match &expr.kind {
            ast::ExprKind::Literal(lit) => {
                let name = match lit {
                    ast::Literal::Unit => "Unit",
                    ast::Literal::Bool(_) => "Bool",
                    ast::Literal::Int { suffix, .. } => match suffix {
                        Some(ast::IntLitSuffix::I8) => "Int8",
                        Some(ast::IntLitSuffix::I16) => "Int16",
                        Some(ast::IntLitSuffix::I32) => "Int32",
                        Some(ast::IntLitSuffix::U8) => "UInt8",
                        Some(ast::IntLitSuffix::U16) => "UInt16",
                        Some(ast::IntLitSuffix::U32) => "UInt32",
                        Some(ast::IntLitSuffix::U64) => "UInt64",
                        _ => "Int64",
                    },
                    ast::Literal::Decimal(_) => "Decimal",
                    ast::Literal::Float32(_) => "Float32",
                    ast::Literal::Float64(_) => "Float64",
                    ast::Literal::String(_) => "String",
                };
                Some(simple_type_expr(name, expr.span))
            }
            ast::ExprKind::Path { segments, .. } if segments.len() == 1 => {
                if segments[0].name == "self"
                    && let Some(sn) = self_type_name
                {
                    return env
                        .get("self")
                        .cloned()
                        .or_else(|| Some(simple_type_expr(sn, expr.span)));
                }
                env.get(&segments[0].name).cloned()
            }
            ast::ExprKind::Path { segments, .. } if segments.len() == 2 => {
                if self.concrete_enum_variants.contains_key(&segments[0].name) {
                    Some(simple_type_expr(&segments[0].name, expr.span))
                } else {
                    None
                }
            }
            ast::ExprKind::StructLiteral { name, .. } => {
                let resolved = if name.name == "Self" {
                    self_type_name.unwrap_or(&name.name)
                } else {
                    &name.name
                };
                Some(simple_type_expr(resolved, expr.span))
            }
            ast::ExprKind::Tuple(elems) => {
                let mut tys = Vec::with_capacity(elems.len());
                for e in elems {
                    tys.push(self.infer_expr_type(e, env, self_type_name)?);
                }
                Some(ast::TypeExpr {
                    id: ast::NodeId(0),
                    kind: ast::TypeExprKind::Tuple(tys),
                    span: expr.span,
                })
            }
            ast::ExprKind::ArrayLiteral(elems) => {
                let first = elems.first()?;
                let et = self.infer_expr_type(first, env, self_type_name)?;
                Some(ast::TypeExpr {
                    id: ast::NodeId(0),
                    kind: ast::TypeExprKind::Named {
                        path: vec![ast::Ident {
                            name: "Vec".to_string(),
                            span: expr.span,
                        }],
                        args: vec![ast::TypeArg::Type(et)],
                    },
                    span: expr.span,
                })
            }
            ast::ExprKind::Index { receiver, .. } => {
                let rt = self.infer_expr_type(receiver, env, self_type_name)?;
                extract_vec_elem_type(&rt)
            }
            ast::ExprKind::Slice { receiver, .. } => {
                let rt = self.infer_expr_type(receiver, env, self_type_name)?;
                let is_mut = matches!(rt.kind, ast::TypeExprKind::MutSlice(_));
                let et = extract_vec_elem_type(&rt)?;
                Some(ast::TypeExpr {
                    id: ast::NodeId(0),
                    kind: if is_mut {
                        ast::TypeExprKind::MutSlice(Box::new(et))
                    } else {
                        ast::TypeExprKind::Slice(Box::new(et))
                    },
                    span: expr.span,
                })
            }
            ast::ExprKind::TupleIndex { receiver, index, .. } => {
                let rt = self.infer_expr_type(receiver, env, self_type_name)?;
                match &deref_type_expr(&rt).kind {
                    ast::TypeExprKind::Tuple(tys) => tys.get(*index).cloned(),
                    _ => None,
                }
            }
            ast::ExprKind::Field { receiver, field } => {
                let rt = self.infer_expr_type(receiver, env, self_type_name)?;
                let base_name = nominal_type_name(deref_type_expr(&rt))?;
                self.concrete_struct_fields
                    .get(&base_name)?
                    .iter()
                    .find(|(n, _)| n == &field.name)
                    .map(|(_, ty)| ty.clone())
            }
            ast::ExprKind::Call { callee, args } => {
                if let ast::ExprKind::Path {
                    segments,
                    type_args,
                } = &callee.kind
                {
                    if segments.len() == 1 {
                        let name = segments[0].name.as_str();
                        if name == "Some" && args.len() == 1 {
                            let inner = self.infer_expr_type(&args[0], env, self_type_name)?;
                            return Some(ast::TypeExpr {
                                id: ast::NodeId(0),
                                kind: ast::TypeExprKind::Named {
                                    path: vec![ast::Ident {
                                        name: "Option".to_string(),
                                        span: expr.span,
                                    }],
                                    args: vec![ast::TypeArg::Type(inner)],
                                },
                                span: expr.span,
                            });
                        }
                        return self.concrete_fn_returns.get(name).cloned();
                    }
                    if segments.len() == 2 {
                        let lhs = segments[0].name.as_str();
                        let rhs = segments[1].name.as_str();
                        match (lhs, rhs) {
                            ("Money", "new") => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "Money".to_string(),
                                            span: expr.span,
                                        }],
                                        args: type_args.clone(),
                                    },
                                    span: expr.span,
                                });
                            }
                            ("Decimal", "from_i64") => {
                                return Some(simple_type_expr("Decimal", expr.span));
                            }
                            ("Decimal", "parse") => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "Result".to_string(),
                                            span: expr.span,
                                        }],
                                        args: vec![
                                            ast::TypeArg::Type(simple_type_expr("Decimal", expr.span)),
                                            ast::TypeArg::Type(simple_type_expr("Error", expr.span)),
                                        ],
                                    },
                                    span: expr.span,
                                });
                            }
                            ("Int64", "parse") => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "Result".to_string(),
                                            span: expr.span,
                                        }],
                                        args: vec![
                                            ast::TypeArg::Type(simple_type_expr("Int64", expr.span)),
                                            ast::TypeArg::Type(simple_type_expr("Error", expr.span)),
                                        ],
                                    },
                                    span: expr.span,
                                });
                            }
                            ("Bytes", "new") => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "Vec".to_string(),
                                            span: expr.span,
                                        }],
                                        args: vec![ast::TypeArg::Type(simple_type_expr(
                                            "UInt8", expr.span,
                                        ))],
                                    },
                                    span: expr.span,
                                });
                            }
                            ("String", "from_utf8") => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "Result".to_string(),
                                            span: expr.span,
                                        }],
                                        args: vec![
                                            ast::TypeArg::Type(simple_type_expr(
                                                "String", expr.span,
                                            )),
                                            ast::TypeArg::Type(simple_type_expr(
                                                "Error", expr.span,
                                            )),
                                        ],
                                    },
                                    span: expr.span,
                                });
                            }
                            (ty_name, fn_name)
                                if matches!(
                                    ty_name,
                                    "Int8"
                                        | "Int16"
                                        | "Int32"
                                        | "Int64"
                                        | "UInt8"
                                        | "UInt16"
                                        | "UInt32"
                                        | "UInt64"
                                ) =>
                            {
                                if fn_name.starts_with("from_") {
                                    return Some(simple_type_expr(ty_name, expr.span));
                                }
                                if fn_name.starts_with("try_from_") {
                                    return Some(ast::TypeExpr {
                                        id: ast::NodeId(0),
                                        kind: ast::TypeExprKind::Named {
                                            path: vec![ast::Ident {
                                                name: "Result".to_string(),
                                                span: expr.span,
                                            }],
                                            args: vec![
                                                ast::TypeArg::Type(simple_type_expr(
                                                    ty_name, expr.span,
                                                )),
                                                ast::TypeArg::Type(simple_type_expr(
                                                    "Error", expr.span,
                                                )),
                                            ],
                                        },
                                        span: expr.span,
                                    });
                                }
                            }
                            ("Percentage", "new") => {
                                return Some(simple_type_expr("Percentage", expr.span));
                            }
                            ("DynamicMoney", "new") => {
                                return Some(simple_type_expr("DynamicMoney", expr.span));
                            }
                            ("Vec", "new") if !type_args.is_empty() => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "Vec".to_string(),
                                            span: expr.span,
                                        }],
                                        args: type_args.clone(),
                                    },
                                    span: expr.span,
                                });
                            }
                            ("Box", "new") => {
                                let inner = if let Some(ast::TypeArg::Type(t)) = type_args.first() {
                                    Some(t.clone())
                                } else if args.len() == 1 {
                                    self.infer_expr_type(&args[0], env, self_type_name)
                                } else {
                                    None
                                };
                                if let Some(t) = inner {
                                    return Some(ast::TypeExpr {
                                        id: ast::NodeId(0),
                                        kind: ast::TypeExprKind::Named {
                                            path: vec![ast::Ident {
                                                name: "Box".to_string(),
                                                span: expr.span,
                                            }],
                                            args: vec![ast::TypeArg::Type(t)],
                                        },
                                        span: expr.span,
                                    });
                                }
                            }
                            ("HashSet", "new") if type_args.len() == 1 => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "HashSet".to_string(),
                                            span: expr.span,
                                        }],
                                        args: type_args.clone(),
                                    },
                                    span: expr.span,
                                });
                            }
                            ("HashMap", "new") if type_args.len() == 2 => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "HashMap".to_string(),
                                            span: expr.span,
                                        }],
                                        args: type_args.clone(),
                                    },
                                    span: expr.span,
                                });
                            }
                            ("TaskGroup", "new" | "collect_all") if type_args.len() == 1 => {
                                return Some(ast::TypeExpr {
                                    id: ast::NodeId(0),
                                    kind: ast::TypeExprKind::Named {
                                        path: vec![ast::Ident {
                                            name: "TaskGroup".to_string(),
                                            span: expr.span,
                                        }],
                                        args: type_args.clone(),
                                    },
                                    span: expr.span,
                                });
                            }
                            ("Error", "from_code" | "task_cancelled" | "task_failed") => {
                                return Some(simple_type_expr("Error", expr.span));
                            }
                            _ => {
                                if self.concrete_enum_variants.contains_key(lhs) {
                                    return Some(simple_type_expr(lhs, expr.span));
                                }
                                if let Some(rt) =
                                    self.concrete_methods.get(&(lhs.to_string(), rhs.to_string()))
                                {
                                    return Some(replace_self_in_type_expr(rt, lhs));
                                }
                            }
                        }
                    }
                }
                None
            }
            ast::ExprKind::MethodCall {
                receiver, method, ..
            } => {
                let rt = self.infer_expr_type(receiver, env, self_type_name)?;
                if let "as_slice" | "as_mut_slice" = method.name.as_str()
                    && let Some(et) = extract_vec_elem_type(deref_type_expr(&rt))
                {
                    let kind = if method.name == "as_slice" {
                        ast::TypeExprKind::Slice(Box::new(et))
                    } else {
                        ast::TypeExprKind::MutSlice(Box::new(et))
                    };
                    return Some(ast::TypeExpr { id: ast::NodeId(0), kind, span: expr.span });
                }
                let base_name = nominal_type_name(deref_type_expr(&rt))?;
                if let Some(mret) = self
                    .concrete_methods
                    .get(&(base_name.clone(), method.name.clone()))
                {
                    return Some(replace_self_in_type_expr(mret, &base_name));
                }
                match (base_name.as_str(), method.name.as_str()) {
                    (_, "len" | "code" | "completed_count" | "cancelled_count" | "cleanup_count") => {
                        Some(simple_type_expr("Int64", expr.span))
                    }
                    (
                        _,
                        "is_empty" | "contains" | "contains_key" | "starts_with" | "ends_with"
                        | "is_some" | "is_none" | "is_ok" | "is_err" | "is_cancelled",
                    ) => Some(simple_type_expr("Bool", expr.span)),
                    ("TaskReport", "policy_name") => Some(simple_type_expr("String", expr.span)),
                    ("TaskGroup", "run") => {
                        extract_generic_single_arg(deref_type_expr(&rt), "TaskGroup").map(|t| {
                            ast::TypeExpr {
                                id: ast::NodeId(0),
                                kind: ast::TypeExprKind::Named {
                                    path: vec![ast::Ident {
                                        name: "TaskReport".to_string(),
                                        span: expr.span,
                                    }],
                                    args: vec![ast::TypeArg::Type(t)],
                                },
                                span: expr.span,
                            }
                        })
                    }
                    ("String", "trim" | "to_upper" | "to_lower") => {
                        Some(simple_type_expr("String", expr.span))
                    }
                    (_, "clone") => Some(deref_type_expr(&rt).clone()),
                    (_, "to_string") => Some(simple_type_expr("String", expr.span)),
                    ("String", "split") => Some(ast::TypeExpr {
                        id: ast::NodeId(0),
                        kind: ast::TypeExprKind::Named {
                            path: vec![ast::Ident {
                                name: "Vec".to_string(),
                                span: expr.span,
                            }],
                            args: vec![ast::TypeArg::Type(simple_type_expr("String", expr.span))],
                        },
                        span: expr.span,
                    }),
                    ("HashMap", "keys") => extract_generic_arg_at(deref_type_expr(&rt), "HashMap", 0)
                        .map(|k| ast::TypeExpr {
                            id: ast::NodeId(0),
                            kind: ast::TypeExprKind::Named {
                                path: vec![ast::Ident {
                                    name: "Vec".to_string(),
                                    span: expr.span,
                                }],
                                args: vec![ast::TypeArg::Type(k)],
                            },
                            span: expr.span,
                        }),
                    ("HashMap", "values") => extract_generic_arg_at(deref_type_expr(&rt), "HashMap", 1)
                        .map(|v| ast::TypeExpr {
                            id: ast::NodeId(0),
                            kind: ast::TypeExprKind::Named {
                                path: vec![ast::Ident {
                                    name: "Vec".to_string(),
                                    span: expr.span,
                                }],
                                args: vec![ast::TypeArg::Type(v)],
                            },
                            span: expr.span,
                        }),
                    ("HashMap", "get" | "remove") => {
                        extract_generic_arg_at(deref_type_expr(&rt), "HashMap", 1).map(|v| {
                            ast::TypeExpr {
                                id: ast::NodeId(0),
                                kind: ast::TypeExprKind::Named {
                                    path: vec![ast::Ident {
                                        name: "Option".to_string(),
                                        span: expr.span,
                                    }],
                                    args: vec![ast::TypeArg::Type(v)],
                                },
                                span: expr.span,
                            }
                        })
                    }
                    ("Money" | "DynamicMoney", "amount") => {
                        Some(simple_type_expr("Decimal", expr.span))
                    }
                    ("DynamicMoney", "currency") => Some(simple_type_expr("String", expr.span)),
                    ("Option", "unwrap" | "unwrap_or") => {
                        extract_generic_single_arg(deref_type_expr(&rt), "Option")
                    }
                    ("Result", "unwrap") => {
                        extract_generic_arg_at(deref_type_expr(&rt), "Result", 0)
                    }
                    _ => None,
                }
            }
            ast::ExprKind::Binary { op, lhs, .. } => match op {
                ast::BinaryOp::Eq
                | ast::BinaryOp::Ne
                | ast::BinaryOp::Lt
                | ast::BinaryOp::Le
                | ast::BinaryOp::Gt
                | ast::BinaryOp::Ge
                | ast::BinaryOp::And
                | ast::BinaryOp::Or => Some(simple_type_expr("Bool", expr.span)),
                _ => self.infer_expr_type(lhs, env, self_type_name),
            },
            ast::ExprKind::Unary { op, operand } => match op {
                ast::UnaryOp::Not => Some(simple_type_expr("Bool", expr.span)),
                ast::UnaryOp::Neg | ast::UnaryOp::BitNot => {
                    self.infer_expr_type(operand, env, self_type_name)
                }
                ast::UnaryOp::Deref => {
                    let it = self.infer_expr_type(operand, env, self_type_name)?;
                    Some(deref_type_expr(&it).clone())
                }
                ast::UnaryOp::Ref | ast::UnaryOp::RefMut => {
                    let it = self.infer_expr_type(operand, env, self_type_name)?;
                    Some(ast::TypeExpr {
                        id: ast::NodeId(0),
                        kind: ast::TypeExprKind::Reference {
                            mutable: *op == ast::UnaryOp::RefMut,
                            inner: Box::new(it),
                        },
                        span: expr.span,
                    })
                }
            },
            ast::ExprKind::Try(inner) => {
                let it = self.infer_expr_type(inner, env, self_type_name)?;
                extract_generic_arg_at(&it, "Result", 0)
            }
            _ => None,
        }
    }
}

// ============================================================================
// Pure AST Type Substitution, Unification, Mangling & Fresh NodeId Helpers
// ============================================================================

fn simple_type_expr(name: &str, span: Span) -> ast::TypeExpr {
    ast::TypeExpr {
        id: ast::NodeId(0),
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: name.to_string(),
                span,
            }],
            args: Vec::new(),
        },
        span,
    }
}

fn deref_type_expr(te: &ast::TypeExpr) -> &ast::TypeExpr {
    match &te.kind {
        ast::TypeExprKind::Reference { inner, .. } => inner.as_ref(),
        _ => te,
    }
}

fn nominal_type_name(te: &ast::TypeExpr) -> Option<String> {
    match &te.kind {
        ast::TypeExprKind::Named { path, .. } if path.len() == 1 => Some(path[0].name.clone()),
        _ => None,
    }
}

fn extract_type_args(args: &[ast::TypeArg]) -> Vec<ast::TypeExpr> {
    args.iter()
        .filter_map(|a| match a {
            ast::TypeArg::Type(t) => Some(t.clone()),
            ast::TypeArg::IntConst(_, _) => None,
        })
        .collect()
}

fn extract_vec_elem_type(te: &ast::TypeExpr) -> Option<ast::TypeExpr> {
    match &te.kind {
        ast::TypeExprKind::Slice(elem) | ast::TypeExprKind::MutSlice(elem) => {
            return Some(elem.as_ref().clone());
        }
        _ => {}
    }
    extract_generic_single_arg(deref_type_expr(te), "Vec")
}

fn extract_generic_single_arg(te: &ast::TypeExpr, wrapper: &str) -> Option<ast::TypeExpr> {
    extract_generic_arg_at(te, wrapper, 0)
}

fn extract_generic_arg_at(
    te: &ast::TypeExpr,
    wrapper: &str,
    index: usize,
) -> Option<ast::TypeExpr> {
    if let ast::TypeExprKind::Named { path, args } = &te.kind
        && path.len() == 1
        && path[0].name == wrapper
        && let Some(ast::TypeArg::Type(inner)) = args.get(index)
    {
        return Some(inner.clone());
    }
    None
}

fn mangle_type_expr(te: &ast::TypeExpr) -> String {
    match &te.kind {
        ast::TypeExprKind::Reference { mutable: true, inner } => {
            format!("RefMut_{}", mangle_type_expr(inner))
        }
        ast::TypeExprKind::Reference {
            mutable: false,
            inner,
        } => format!("Ref_{}", mangle_type_expr(inner)),
        ast::TypeExprKind::Tuple(elems) => {
            let parts: Vec<String> = elems.iter().map(mangle_type_expr).collect();
            format!("Tup_{}", parts.join("_"))
        }
        ast::TypeExprKind::Slice(elem) => format!("Slice_{}", mangle_type_expr(elem)),
        ast::TypeExprKind::MutSlice(elem) => format!("MutSlice_{}", mangle_type_expr(elem)),
        ast::TypeExprKind::RawPtr {
            mutable: false,
            inner,
        } => format!("PtrConst_{}", mangle_type_expr(inner)),
        ast::TypeExprKind::RawPtr {
            mutable: true,
            inner,
        } => format!("PtrMut_{}", mangle_type_expr(inner)),
        ast::TypeExprKind::Fn {
            params,
            return_type,
        } => {
            let ps: Vec<String> = params.iter().map(mangle_type_expr).collect();
            format!("Fn_{}_To_{}", ps.join("_"), mangle_type_expr(return_type))
        }
        ast::TypeExprKind::Named { path, args } => {
            let base = path
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("_");
            if args.is_empty() {
                base
            } else {
                let parts: Vec<String> = args
                    .iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => mangle_type_expr(t),
                        ast::TypeArg::IntConst(n, _) => n.to_string(),
                    })
                    .collect();
                format!("{base}_{}", parts.join("_"))
            }
        }
    }
}

fn display_type_expr(te: &ast::TypeExpr) -> String {
    match &te.kind {
        ast::TypeExprKind::Reference { mutable: true, inner } => {
            format!("&mut {}", display_type_expr(inner))
        }
        ast::TypeExprKind::Reference {
            mutable: false,
            inner,
        } => format!("&{}", display_type_expr(inner)),
        ast::TypeExprKind::Tuple(elems) => {
            let parts: Vec<String> = elems.iter().map(display_type_expr).collect();
            format!("({})", parts.join(", "))
        }
        ast::TypeExprKind::Slice(elem) => format!("&[{}]", display_type_expr(elem)),
        ast::TypeExprKind::MutSlice(elem) => format!("&mut [{}]", display_type_expr(elem)),
        ast::TypeExprKind::RawPtr {
            mutable: false,
            inner,
        } => format!("*const {}", display_type_expr(inner)),
        ast::TypeExprKind::RawPtr {
            mutable: true,
            inner,
        } => format!("*mut {}", display_type_expr(inner)),
        ast::TypeExprKind::Fn {
            params,
            return_type,
        } => {
            let ps: Vec<String> = params.iter().map(display_type_expr).collect();
            format!("fn({}) -> {}", ps.join(", "), display_type_expr(return_type))
        }
        ast::TypeExprKind::Named { path, args } => {
            let base = path
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("::");
            if args.is_empty() {
                base
            } else {
                let parts: Vec<String> = args
                    .iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => display_type_expr(t),
                        ast::TypeArg::IntConst(n, _) => n.to_string(),
                    })
                    .collect();
                format!("{base}<{}>", parts.join(", "))
            }
        }
    }
}

fn unify_type_expr(
    pattern: &ast::TypeExpr,
    concrete: &ast::TypeExpr,
    tp_names: &HashSet<&str>,
    mangled_to_origin: &HashMap<String, (String, Vec<ast::TypeExpr>)>,
    bindings: &mut HashMap<String, ast::TypeExpr>,
) {
    match (&pattern.kind, &concrete.kind) {
        (ast::TypeExprKind::Named { path, args }, _)
            if path.len() == 1 && args.is_empty() && tp_names.contains(path[0].name.as_str()) =>
        {
            bindings
                .entry(path[0].name.clone())
                .or_insert_with(|| concrete.clone());
        }
        (
            ast::TypeExprKind::Reference { inner: pi, .. },
            ast::TypeExprKind::Reference { inner: ci, .. },
        ) => {
            unify_type_expr(pi, ci, tp_names, mangled_to_origin, bindings);
        }
        (
            ast::TypeExprKind::Slice(pi) | ast::TypeExprKind::MutSlice(pi),
            ast::TypeExprKind::Slice(ci) | ast::TypeExprKind::MutSlice(ci),
        ) => {
            unify_type_expr(pi, ci, tp_names, mangled_to_origin, bindings);
        }
        (ast::TypeExprKind::Tuple(ps), ast::TypeExprKind::Tuple(cs)) if ps.len() == cs.len() => {
            for (p, c) in ps.iter().zip(cs.iter()) {
                unify_type_expr(p, c, tp_names, mangled_to_origin, bindings);
            }
        }
        (
            ast::TypeExprKind::Named {
                path: pp,
                args: pa,
            },
            ast::TypeExprKind::Named {
                path: cp,
                args: ca,
            },
        ) if pp.len() == 1 && cp.len() == 1 => {
            if pp[0].name == cp[0].name && pa.len() == ca.len() {
                for (p, c) in pa.iter().zip(ca.iter()) {
                    if let (ast::TypeArg::Type(pt), ast::TypeArg::Type(ct)) = (p, c) {
                        unify_type_expr(pt, ct, tp_names, mangled_to_origin, bindings);
                    }
                }
            } else if ca.is_empty()
                && let Some((orig_base, orig_args)) = mangled_to_origin.get(&cp[0].name)
                && orig_base == &pp[0].name
                && pa.len() == orig_args.len()
            {
                for (p, ct) in pa.iter().zip(orig_args.iter()) {
                    if let ast::TypeArg::Type(pt) = p {
                        unify_type_expr(pt, ct, tp_names, mangled_to_origin, bindings);
                    }
                }
            }
        }
        _ => {}
    }
}

fn match_impl_target_args(
    type_params: &[ast::TypeParam],
    target_args: &[ast::TypeArg],
    concrete_args: &[ast::TypeExpr],
) -> Option<HashMap<String, ast::TypeExpr>> {
    let target_tys = extract_type_args(target_args);
    if target_tys.len() != concrete_args.len() {
        return None;
    }
    let tp_names: HashSet<&str> = type_params.iter().map(|tp| tp.name.name.as_str()).collect();
    let mut subst = HashMap::new();
    for (pat, conc) in target_tys.iter().zip(concrete_args.iter()) {
        if let ast::TypeExprKind::Named { path, args } = &pat.kind
            && path.len() == 1
            && args.is_empty()
            && tp_names.contains(path[0].name.as_str())
        {
            if let Some(prev) = subst.get(&path[0].name) {
                if mangle_type_expr(prev) != mangle_type_expr(conc) {
                    return None;
                }
            } else {
                subst.insert(path[0].name.clone(), conc.clone());
            }
        } else if mangle_type_expr(pat) != mangle_type_expr(conc) {
            return None;
        }
    }
    for tp in type_params {
        if !subst.contains_key(&tp.name.name) {
            return None;
        }
    }
    Some(subst)
}

fn replace_self_in_type_expr(te: &ast::TypeExpr, target_name: &str) -> ast::TypeExpr {
    let mut cloned = te.clone();
    cloned.kind = match &te.kind {
        ast::TypeExprKind::Reference { mutable, inner } => ast::TypeExprKind::Reference {
            mutable: *mutable,
            inner: Box::new(replace_self_in_type_expr(inner, target_name)),
        },
        ast::TypeExprKind::Tuple(elems) => ast::TypeExprKind::Tuple(
            elems
                .iter()
                .map(|e| replace_self_in_type_expr(e, target_name))
                .collect(),
        ),
        ast::TypeExprKind::Slice(elem) => {
            ast::TypeExprKind::Slice(Box::new(replace_self_in_type_expr(elem, target_name)))
        }
        ast::TypeExprKind::MutSlice(elem) => {
            ast::TypeExprKind::MutSlice(Box::new(replace_self_in_type_expr(elem, target_name)))
        }
        ast::TypeExprKind::RawPtr { mutable, inner } => ast::TypeExprKind::RawPtr {
            mutable: *mutable,
            inner: Box::new(replace_self_in_type_expr(inner, target_name)),
        },
        ast::TypeExprKind::Fn {
            params,
            return_type,
        } => ast::TypeExprKind::Fn {
            params: params
                .iter()
                .map(|p| replace_self_in_type_expr(p, target_name))
                .collect(),
            return_type: Box::new(replace_self_in_type_expr(return_type, target_name)),
        },
        ast::TypeExprKind::Named { path, args } => {
            let mut new_path = path.clone();
            if new_path.len() == 1 && new_path[0].name == "Self" {
                new_path[0].name = target_name.to_string();
            }
            let new_args = args
                .iter()
                .map(|a| match a {
                    ast::TypeArg::Type(t) => {
                        ast::TypeArg::Type(replace_self_in_type_expr(t, target_name))
                    }
                    other => other.clone(),
                })
                .collect();
            ast::TypeExprKind::Named {
                path: new_path,
                args: new_args,
            }
        }
    };
    cloned
}

fn substitute_type_expr(
    te: ast::TypeExpr,
    subst: &HashMap<String, ast::TypeExpr>,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::TypeExpr {
    let span = te.span;
    match te.kind {
        ast::TypeExprKind::Named { path, args }
            if path.len() == 1 && args.is_empty() && subst.contains_key(&path[0].name) =>
        {
            let mut rep = subst[&path[0].name].clone();
            reassign_type_expr_ids(&mut rep, alloc);
            rep.span = span;
            rep
        }
        ast::TypeExprKind::Named { path, args } => ast::TypeExpr {
            id: alloc(),
            kind: ast::TypeExprKind::Named {
                path,
                args: args
                    .into_iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => {
                            ast::TypeArg::Type(substitute_type_expr(t, subst, alloc))
                        }
                        other => other,
                    })
                    .collect(),
            },
            span,
        },
        ast::TypeExprKind::Reference { mutable, inner } => ast::TypeExpr {
            id: alloc(),
            kind: ast::TypeExprKind::Reference {
                mutable,
                inner: Box::new(substitute_type_expr(*inner, subst, alloc)),
            },
            span,
        },
        ast::TypeExprKind::Tuple(elems) => ast::TypeExpr {
            id: alloc(),
            kind: ast::TypeExprKind::Tuple(
                elems
                    .into_iter()
                    .map(|e| substitute_type_expr(e, subst, alloc))
                    .collect(),
            ),
            span,
        },
        ast::TypeExprKind::Slice(elem) => ast::TypeExpr {
            id: alloc(),
            kind: ast::TypeExprKind::Slice(Box::new(substitute_type_expr(*elem, subst, alloc))),
            span,
        },
        ast::TypeExprKind::MutSlice(elem) => ast::TypeExpr {
            id: alloc(),
            kind: ast::TypeExprKind::MutSlice(Box::new(substitute_type_expr(*elem, subst, alloc))),
            span,
        },
        ast::TypeExprKind::RawPtr { mutable, inner } => ast::TypeExpr {
            id: alloc(),
            kind: ast::TypeExprKind::RawPtr {
                mutable,
                inner: Box::new(substitute_type_expr(*inner, subst, alloc)),
            },
            span,
        },
        ast::TypeExprKind::Fn {
            params,
            return_type,
        } => ast::TypeExpr {
            id: alloc(),
            kind: ast::TypeExprKind::Fn {
                params: params
                    .into_iter()
                    .map(|p| substitute_type_expr(p, subst, alloc))
                    .collect(),
                return_type: Box::new(substitute_type_expr(*return_type, subst, alloc)),
            },
            span,
        },
    }
}

fn reassign_type_expr_ids(te: &mut ast::TypeExpr, alloc: &mut impl FnMut() -> ast::NodeId) {
    te.id = alloc();
    match &mut te.kind {
        ast::TypeExprKind::Reference { inner, .. } | ast::TypeExprKind::RawPtr { inner, .. } => {
            reassign_type_expr_ids(inner, alloc)
        }
        ast::TypeExprKind::Tuple(elems) => {
            for e in elems {
                reassign_type_expr_ids(e, alloc);
            }
        }
        ast::TypeExprKind::Slice(elem) | ast::TypeExprKind::MutSlice(elem) => {
            reassign_type_expr_ids(elem, alloc)
        }
        ast::TypeExprKind::Fn {
            params,
            return_type,
        } => {
            for p in params {
                reassign_type_expr_ids(p, alloc);
            }
            reassign_type_expr_ids(return_type, alloc);
        }
        ast::TypeExprKind::Named { args, .. } => {
            for a in args {
                if let ast::TypeArg::Type(t) = a {
                    reassign_type_expr_ids(t, alloc);
                }
            }
        }
    }
}

fn substitute_struct(
    mut s: ast::StructDecl,
    subst: &HashMap<String, ast::TypeExpr>,
    mangled: &str,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::StructDecl {
    s.id = alloc();
    s.name.name = mangled.to_string();
    s.type_params.clear();
    for f in &mut s.fields {
        f.ty = substitute_type_expr(f.ty.clone(), subst, alloc);
    }
    s
}

fn substitute_enum(
    mut e: ast::EnumDecl,
    subst: &HashMap<String, ast::TypeExpr>,
    mangled: &str,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::EnumDecl {
    e.id = alloc();
    e.name.name = mangled.to_string();
    e.type_params.clear();
    for v in &mut e.variants {
        v.fields = v
            .fields
            .drain(..)
            .map(|t| substitute_type_expr(t, subst, alloc))
            .collect();
    }
    e
}

fn substitute_impl(
    mut imp: ast::ImplDecl,
    subst: &HashMap<String, ast::TypeExpr>,
    base_name: &str,
    mangled: &str,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::ImplDecl {
    imp.id = alloc();
    imp.type_params.clear();
    imp.target.name = mangled.to_string();
    imp.target_type_args.clear();
    imp.methods = imp
        .methods
        .into_iter()
        .map(|m| {
            let mname = m.name.name.clone();
            substitute_fn(m, subst, &mname, Some(base_name), Some(mangled), alloc)
        })
        .collect();
    imp
}

fn substitute_fn(
    mut f: ast::FunctionDecl,
    subst: &HashMap<String, ast::TypeExpr>,
    new_name: &str,
    owner_base: Option<&str>,
    owner_mangled: Option<&str>,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::FunctionDecl {
    f.id = alloc();
    f.is_pub = false;
    f.name.name = new_name.to_string();
    f.type_params.clear();
    for p in &mut f.params {
        p.id = alloc();
        p.ty = substitute_type_expr(p.ty.clone(), subst, alloc);
    }
    f.return_type = f
        .return_type
        .take()
        .map(|t| substitute_type_expr(t, subst, alloc));
    f.body = substitute_block(f.body, subst, owner_base, owner_mangled, alloc);
    f
}

fn substitute_block(
    mut b: ast::Block,
    subst: &HashMap<String, ast::TypeExpr>,
    owner_base: Option<&str>,
    owner_mangled: Option<&str>,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::Block {
    b.stmts = b
        .stmts
        .into_iter()
        .map(|s| substitute_stmt(s, subst, owner_base, owner_mangled, alloc))
        .collect();
    b.tail = b
        .tail
        .take()
        .map(|e| Box::new(substitute_expr(*e, subst, owner_base, owner_mangled, alloc)));
    b
}

fn substitute_stmt(
    mut s: ast::Stmt,
    subst: &HashMap<String, ast::TypeExpr>,
    owner_base: Option<&str>,
    owner_mangled: Option<&str>,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::Stmt {
    s.id = alloc();
    s.kind = match s.kind {
        ast::StmtKind::Let {
            mutable,
            name,
            ty,
            init,
        } => ast::StmtKind::Let {
            mutable,
            name,
            ty: ty.map(|t| substitute_type_expr(t, subst, alloc)),
            init: substitute_expr(init, subst, owner_base, owner_mangled, alloc),
        },
        ast::StmtKind::Assign { target, value } => ast::StmtKind::Assign {
            target: match target {
                ast::AssignTarget::Index { root, index } => ast::AssignTarget::Index {
                    root,
                    index: Box::new(substitute_expr(
                        *index,
                        subst,
                        owner_base,
                        owner_mangled,
                        alloc,
                    )),
                },
                other => other,
            },
            value: substitute_expr(value, subst, owner_base, owner_mangled, alloc),
        },
        ast::StmtKind::Return(opt) => ast::StmtKind::Return(
            opt.map(|e| substitute_expr(e, subst, owner_base, owner_mangled, alloc)),
        ),
        ast::StmtKind::Discard(e) => {
            ast::StmtKind::Discard(substitute_expr(e, subst, owner_base, owner_mangled, alloc))
        }
        ast::StmtKind::Assert { cond, message } => ast::StmtKind::Assert {
            cond: substitute_expr(cond, subst, owner_base, owner_mangled, alloc),
            message: message.map(|m| substitute_expr(m, subst, owner_base, owner_mangled, alloc)),
        },
        ast::StmtKind::While { cond, body } => ast::StmtKind::While {
            cond: substitute_expr(cond, subst, owner_base, owner_mangled, alloc),
            body: substitute_block(body, subst, owner_base, owner_mangled, alloc),
        },
        ast::StmtKind::For { var, iter, body } => ast::StmtKind::For {
            var,
            iter: match iter {
                ast::ForIter::Range { start, end } => ast::ForIter::Range {
                    start: substitute_expr(start, subst, owner_base, owner_mangled, alloc),
                    end: substitute_expr(end, subst, owner_base, owner_mangled, alloc),
                },
                ast::ForIter::Collection(c) => ast::ForIter::Collection(substitute_expr(
                    c,
                    subst,
                    owner_base,
                    owner_mangled,
                    alloc,
                )),
            },
            body: substitute_block(body, subst, owner_base, owner_mangled, alloc),
        },
        ast::StmtKind::Expr(e) => {
            ast::StmtKind::Expr(substitute_expr(e, subst, owner_base, owner_mangled, alloc))
        }
        other @ (ast::StmtKind::Break | ast::StmtKind::Continue) => other,
    };
    s
}

fn substitute_expr(
    mut e: ast::Expr,
    subst: &HashMap<String, ast::TypeExpr>,
    owner_base: Option<&str>,
    owner_mangled: Option<&str>,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::Expr {
    e.id = alloc();
    e.kind = match e.kind {
        ast::ExprKind::Path {
            mut segments,
            type_args,
        } => {
            if segments.len() == 2
                && let Some(sub_ty) = subst.get(&segments[0].name)
                && let Some(n) = nominal_type_name(sub_ty)
            {
                segments[0].name = n;
            }
            if segments.len() == 2
                && let (Some(ob), Some(om)) = (owner_base, owner_mangled)
                && segments[0].name == ob
                && type_args.is_empty()
            {
                segments[0].name = om.to_string();
            }
            let type_args = type_args
                .into_iter()
                .map(|a| match a {
                    ast::TypeArg::Type(t) => {
                        ast::TypeArg::Type(substitute_type_expr(t, subst, alloc))
                    }
                    other => other,
                })
                .collect();
            ast::ExprKind::Path {
                segments,
                type_args,
            }
        }
        ast::ExprKind::StructLiteral {
            mut name,
            type_args,
            fields,
        } => {
            if let (Some(ob), Some(om)) = (owner_base, owner_mangled)
                && name.name == ob
                && type_args.is_empty()
            {
                name.name = om.to_string();
            }
            let type_args = type_args
                .into_iter()
                .map(|a| match a {
                    ast::TypeArg::Type(t) => {
                        ast::TypeArg::Type(substitute_type_expr(t, subst, alloc))
                    }
                    other => other,
                })
                .collect();
            let fields = fields
                .into_iter()
                .map(|mut f| {
                    f.value = substitute_expr(f.value, subst, owner_base, owner_mangled, alloc);
                    f
                })
                .collect();
            ast::ExprKind::StructLiteral {
                name,
                type_args,
                fields,
            }
        }
        ast::ExprKind::Unary { op, operand } => ast::ExprKind::Unary {
            op,
            operand: Box::new(substitute_expr(
                *operand,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
        },
        ast::ExprKind::Binary { op, lhs, rhs } => ast::ExprKind::Binary {
            op,
            lhs: Box::new(substitute_expr(*lhs, subst, owner_base, owner_mangled, alloc)),
            rhs: Box::new(substitute_expr(*rhs, subst, owner_base, owner_mangled, alloc)),
        },
        ast::ExprKind::Call { callee, args } => ast::ExprKind::Call {
            callee: Box::new(substitute_expr(
                *callee,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            args: args
                .into_iter()
                .map(|a| substitute_expr(a, subst, owner_base, owner_mangled, alloc))
                .collect(),
        },
        ast::ExprKind::MethodCall {
            receiver,
            method,
            args,
        } => ast::ExprKind::MethodCall {
            receiver: Box::new(substitute_expr(
                *receiver,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            method,
            args: args
                .into_iter()
                .map(|a| substitute_expr(a, subst, owner_base, owner_mangled, alloc))
                .collect(),
        },
        ast::ExprKind::Field { receiver, field } => ast::ExprKind::Field {
            receiver: Box::new(substitute_expr(
                *receiver,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            field,
        },
        ast::ExprKind::TupleIndex {
            receiver,
            index,
            index_span,
        } => ast::ExprKind::TupleIndex {
            receiver: Box::new(substitute_expr(
                *receiver,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            index,
            index_span,
        },
        ast::ExprKind::Tuple(elems) => ast::ExprKind::Tuple(
            elems
                .into_iter()
                .map(|x| substitute_expr(x, subst, owner_base, owner_mangled, alloc))
                .collect(),
        ),
        ast::ExprKind::ArrayLiteral(elems) => ast::ExprKind::ArrayLiteral(
            elems
                .into_iter()
                .map(|x| substitute_expr(x, subst, owner_base, owner_mangled, alloc))
                .collect(),
        ),
        ast::ExprKind::Index { receiver, index } => ast::ExprKind::Index {
            receiver: Box::new(substitute_expr(
                *receiver,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            index: Box::new(substitute_expr(
                *index,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
        },
        ast::ExprKind::Slice {
            receiver,
            start,
            end,
        } => ast::ExprKind::Slice {
            receiver: Box::new(substitute_expr(
                *receiver,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            start: Box::new(substitute_expr(
                *start,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            end: Box::new(substitute_expr(
                *end,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
        },
        ast::ExprKind::Closure {
            mut params,
            return_type,
            body,
        } => {
            for p in &mut params {
                p.id = alloc();
                p.ty = p.ty.take().map(|t| substitute_type_expr(t, subst, alloc));
            }
            ast::ExprKind::Closure {
                params,
                return_type: return_type.map(|t| substitute_type_expr(t, subst, alloc)),
                body: Box::new(substitute_expr(
                    *body,
                    subst,
                    owner_base,
                    owner_mangled,
                    alloc,
                )),
            }
        }
        ast::ExprKind::Cast {
            expr: inner,
            target,
        } => ast::ExprKind::Cast {
            expr: Box::new(substitute_expr(
                *inner,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            target: substitute_type_expr(target, subst, alloc),
        },
        ast::ExprKind::Try(inner) => ast::ExprKind::Try(Box::new(substitute_expr(
            *inner,
            subst,
            owner_base,
            owner_mangled,
            alloc,
        ))),
        ast::ExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => ast::ExprKind::If {
            cond: Box::new(substitute_expr(*cond, subst, owner_base, owner_mangled, alloc)),
            then_branch: substitute_block(then_branch, subst, owner_base, owner_mangled, alloc),
            else_branch: else_branch.map(|eb| {
                Box::new(substitute_expr(*eb, subst, owner_base, owner_mangled, alloc))
            }),
        },
        ast::ExprKind::Match { scrutinee, arms } => ast::ExprKind::Match {
            scrutinee: Box::new(substitute_expr(
                *scrutinee,
                subst,
                owner_base,
                owner_mangled,
                alloc,
            )),
            arms: arms
                .into_iter()
                .map(|mut arm| {
                    arm.id = alloc();
                    arm.pattern = substitute_pattern(arm.pattern, owner_base, owner_mangled, alloc);
                    arm.body = substitute_expr(arm.body, subst, owner_base, owner_mangled, alloc);
                    arm
                })
                .collect(),
        },
        ast::ExprKind::Block(b) => {
            ast::ExprKind::Block(substitute_block(b, subst, owner_base, owner_mangled, alloc))
        }
        ast::ExprKind::UnsafeBlock(b) => ast::ExprKind::UnsafeBlock(substitute_block(
            b,
            subst,
            owner_base,
            owner_mangled,
            alloc,
        )),
        other @ (ast::ExprKind::Literal(_) | ast::ExprKind::Error) => other,
    };
    e
}

fn substitute_pattern(
    mut pat: ast::Pattern,
    owner_base: Option<&str>,
    owner_mangled: Option<&str>,
    alloc: &mut impl FnMut() -> ast::NodeId,
) -> ast::Pattern {
    pat.id = alloc();
    pat.kind = match pat.kind {
        ast::PatternKind::Some(mut b) => {
            b.id = alloc();
            ast::PatternKind::Some(b)
        }
        ast::PatternKind::Ok(mut b) => {
            b.id = alloc();
            ast::PatternKind::Ok(b)
        }
        ast::PatternKind::Err(mut b) => {
            b.id = alloc();
            ast::PatternKind::Err(b)
        }
        ast::PatternKind::Variant {
            module_alias,
            mut enum_name,
            variant,
            mut bindings,
        } => {
            if let (Some(ob), Some(om)) = (owner_base, owner_mangled)
                && enum_name.name == ob
            {
                enum_name.name = om.to_string();
            }
            for b in &mut bindings {
                b.id = alloc();
            }
            ast::PatternKind::Variant {
                module_alias,
                enum_name,
                variant,
                bindings,
            }
        }
        other => other,
    };
    pat
}
