//! Name and scope resolution for VELO (VELO-SPEC-003, VELO-SPEC-007).

use std::collections::HashMap;
use velo_ast::*;
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_span::Span;

/// Unique resolved symbol identifier within a compilation unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolId(pub u32);

/// Classification of a resolved symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    ExternFunction,
    Param,
    Local { mutable: bool },
    Struct,
    Enum,
    Trait,
    Const,
    TypeAlias,
    Builtin,
}

#[derive(Debug, Clone)]
pub struct SymbolInfo {
    pub id: SymbolId,
    pub name: String,
    pub kind: SymbolKind,
    pub span: Span,
}

/// Resolution table produced by [`resolve_program`].
#[derive(Debug, Default, Clone)]
pub struct Resolution {
    pub symbols: Vec<SymbolInfo>,
    /// Maps declaration or reference AST `NodeId` to its resolved `SymbolId`.
    pub node_symbols: HashMap<NodeId, SymbolId>,
    /// Top-level items by name.
    pub top_level: HashMap<String, SymbolId>,
    /// Ordered, deduplicated outer local/param `SymbolId`s captured by each `ExprKind::Closure`.
    pub closure_captures: HashMap<NodeId, Vec<SymbolId>>,
}

impl Resolution {
    pub fn symbol(&self, id: SymbolId) -> &SymbolInfo {
        &self.symbols[id.0 as usize]
    }

    pub fn lookup_node(&self, node: NodeId) -> Option<&SymbolInfo> {
        self.node_symbols.get(&node).map(|&id| self.symbol(id))
    }
}

/// Performs lexical name and scope resolution on a parsed [`Program`].
pub fn resolve_program(program: &Program, diags: &mut DiagnosticBag) -> Resolution {
    let mut resolver = Resolver {
        res: Resolution::default(),
        scopes: Vec::new(),
        closure_stack: Vec::new(),
        diags,
    };
    resolver.resolve(program);
    resolver.res
}

struct Resolver<'a> {
    res: Resolution,
    scopes: Vec<HashMap<String, SymbolId>>,
    /// Active enclosing closures: `(scope_depth_at_entry, captured_symbol_ids)`.
    closure_stack: Vec<(usize, Vec<SymbolId>)>,
    diags: &'a mut DiagnosticBag,
}

const PRELUDE_VALUES: &[&str] = &[
    "print",
    "println",
    "__velo_fs_read_bytes",
    "__velo_fs_write_bytes",
    "__velo_fs_exists",
    "__velo_io_eprint",
    "__velo_str_bytes",
    "__velo_str_adopt",
    "__velo_bytes_append",
    "__velo_bytes_zero",
    "__velo_bytes_clear",
    "__velo_bytes_find",
    "__velo_fs_open_read",
    "__velo_fs_open_write",
    "__velo_fs_read",
    "__velo_fs_write",
    "__velo_fs_close",
    "__velo_io_write",
    "__velo_io_read_line_bytes",
    "__velo_env_args",
    "__velo_env_var",
    "__velo_process_exit",
    "__velo_crypto_random_bytes",
    "__velo_clock_now_ms",
    "__velo_crypto_zeroize",
    "__velo_crypto_ct_eq",
    "__velo_crypto_ct_select_u8",
    "__velo_crypto_ct_select_i16",
    "__velo_crypto_ct_select_u32",
    "Ptr",
    "Arena",
    "Ok",
    "Err",
    "Some",
    "None",
    "Decimal",
    "BigDecimal",
    "Money",
    "DynamicMoney",
    "Rate",
    "Percentage",
    "RoundingMode",
    "DecimalError",
    "Error",
    "Vec",
    "Bytes",
    "Box",
    "HashMap",
    "HashSet",
    "CancelToken",
    "TaskGroup",
    "TaskReport",
    "Int8",
    "Int16",
    "Int32",
    "Int64",
    "UInt8",
    "UInt16",
    "UInt32",
    "UInt64",
    "Float32",
    "Float64",
    "Bool",
    "String",
    "Unit",
    "Never",
    "USD",
    "EUR",
    "PEN",
    "GBP",
    "JPY",
];

impl<'a> Resolver<'a> {
    fn alloc_symbol(&mut self, name: String, kind: SymbolKind, span: Span) -> SymbolId {
        let id = SymbolId(self.res.symbols.len() as u32);
        self.res.symbols.push(SymbolInfo {
            id,
            name,
            kind,
            span,
        });
        id
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn define_in_current_scope(
        &mut self,
        name: String,
        kind: SymbolKind,
        span: Span,
        allow_shadow: bool,
    ) -> SymbolId {
        if !allow_shadow
            && let Some(existing_id) = self.scopes.last().and_then(|s| s.get(&name)).copied()
        {
            let prev_span = self.res.symbol(existing_id).span;
            self.diags.push(
                Diagnostic::error(
                    "E0202",
                    format!("duplicate definition of `{name}` in the same scope"),
                    span,
                )
                .with_label(prev_span, "previously defined here"),
            );
            return existing_id;
        }
        let id = self.alloc_symbol(name.clone(), kind, span);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, id);
        }
        id
    }

    fn lookup(&self, name: &str) -> Option<SymbolId> {
        self.lookup_with_depth(name).map(|(id, _)| id)
    }

    fn lookup_with_depth(&self, name: &str) -> Option<(SymbolId, usize)> {
        for (depth, scope) in self.scopes.iter().enumerate().rev() {
            if let Some(&id) = scope.get(name) {
                return Some((id, depth));
            }
        }
        None
    }

    fn record_capture(&mut self, sym_id: SymbolId, def_depth: usize) {
        let kind = self.res.symbol(sym_id).kind;
        if !matches!(kind, SymbolKind::Local { .. } | SymbolKind::Param) {
            return;
        }
        for (entry_depth, captures) in &mut self.closure_stack {
            if def_depth < *entry_depth && !captures.contains(&sym_id) {
                captures.push(sym_id);
            }
        }
    }

    fn resolve(&mut self, program: &Program) {
        // Scope 0: prelude builtins
        self.push_scope();
        for &builtin in PRELUDE_VALUES {
            let id = self.alloc_symbol(builtin.to_string(), SymbolKind::Builtin, Span::DUMMY);
            self.scopes[0].insert(builtin.to_string(), id);
        }

        // Scope 1: module top-level declarations (two-pass for mutual recursion)
        self.push_scope();
        for item in &program.items {
            match item {
                Item::Function(f) => {
                    let id = self.define_in_current_scope(
                        f.name.name.clone(),
                        SymbolKind::Function,
                        f.name.span,
                        false,
                    );
                    self.res.node_symbols.insert(f.id, id);
                    self.res.top_level.insert(f.name.name.clone(), id);
                }
                Item::ExternBlock(blk) => {
                    for ef in &blk.functions {
                        let id = self.define_in_current_scope(
                            ef.name.name.clone(),
                            SymbolKind::ExternFunction,
                            ef.name.span,
                            false,
                        );
                        self.res.node_symbols.insert(ef.id, id);
                        self.res.top_level.insert(ef.name.name.clone(), id);
                    }
                }
                Item::Struct(s) => {
                    let id = self.define_in_current_scope(
                        s.name.name.clone(),
                        SymbolKind::Struct,
                        s.name.span,
                        false,
                    );
                    self.res.node_symbols.insert(s.id, id);
                    self.res.top_level.insert(s.name.name.clone(), id);
                }
                Item::Enum(e) => {
                    let id = self.define_in_current_scope(
                        e.name.name.clone(),
                        SymbolKind::Enum,
                        e.name.span,
                        false,
                    );
                    self.res.node_symbols.insert(e.id, id);
                    self.res.top_level.insert(e.name.name.clone(), id);
                }
                Item::Trait(tr) => {
                    let id = self.define_in_current_scope(
                        tr.name.name.clone(),
                        SymbolKind::Trait,
                        tr.name.span,
                        false,
                    );
                    self.res.node_symbols.insert(tr.id, id);
                    self.res.top_level.insert(tr.name.name.clone(), id);
                }
                Item::Const(c) => {
                    let id = self.define_in_current_scope(
                        c.name.name.clone(),
                        SymbolKind::Const,
                        c.name.span,
                        false,
                    );
                    self.res.node_symbols.insert(c.id, id);
                    self.res.top_level.insert(c.name.name.clone(), id);
                }
                Item::TypeAlias(t) => {
                    let id = self.define_in_current_scope(
                        t.name.name.clone(),
                        SymbolKind::TypeAlias,
                        t.name.span,
                        false,
                    );
                    self.res.node_symbols.insert(t.id, id);
                    self.res.top_level.insert(t.name.name.clone(), id);
                }
                Item::Import(_) | Item::Impl(_) => {}
            }
        }

        // Second pass: resolve function bodies, impl blocks, and constants
        for item in &program.items {
            match item {
                Item::Function(f) => self.resolve_function(f),
                Item::Impl(imp) => {
                    if let Some(tr_name) = &imp.trait_name
                        && self.lookup(&tr_name.name).is_none()
                    {
                        self.diags.push(Diagnostic::error(
                            "E0203",
                            format!("cannot implement undefined trait `{}`", tr_name.name),
                            tr_name.span,
                        ));
                    }
                    if let Some(target_id) = self.lookup(&imp.target.name) {
                        self.res.node_symbols.insert(imp.id, target_id);
                        self.push_scope();
                        // Bind `Self` inside `impl Target { ... }` to the target type symbol
                        if let Some(scope) = self.scopes.last_mut() {
                            scope.insert("Self".to_string(), target_id);
                        }
                        for method in &imp.methods {
                            self.resolve_function(method);
                        }
                        self.pop_scope();
                    } else {
                        self.diags.push(Diagnostic::error(
                            "E0203",
                            format!("cannot define `impl` for undefined type `{}`", imp.target.name),
                            imp.target.span,
                        ));
                    }
                }
                Item::Const(c) => self.resolve_expr(&c.value),
                _ => {}
            }
        }

        self.pop_scope();
        self.pop_scope();
    }

    fn resolve_function(&mut self, func: &FunctionDecl) {
        self.push_scope();
        for param in &func.params {
            let id = self.define_in_current_scope(
                param.name.name.clone(),
                SymbolKind::Param,
                param.name.span,
                false,
            );
            self.res.node_symbols.insert(param.id, id);
        }
        self.resolve_block(&func.body);
        self.pop_scope();
    }

    fn resolve_block(&mut self, block: &Block) {
        self.push_scope();
        for stmt in &block.stmts {
            self.resolve_stmt(stmt);
        }
        if let Some(tail) = &block.tail {
            self.resolve_expr(tail);
        }
        self.pop_scope();
    }

    fn resolve_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Let {
                mutable,
                name,
                init,
                ..
            } => {
                // Evaluate initializer BEFORE introducing the new binding
                self.resolve_expr(init);
                if let Some(ident) = name {
                    let id = self.define_in_current_scope(
                        ident.name.clone(),
                        SymbolKind::Local { mutable: *mutable },
                        ident.span,
                        true,
                    );
                    self.res.node_symbols.insert(stmt.id, id);
                }
            }
            StmtKind::Assign { target, value } => {
                if let AssignTarget::Index { index, .. } = target {
                    self.resolve_expr(index);
                }
                self.resolve_expr(value);
                let root = target.root_ident();
                if let Some(id) = self.lookup(&root.name) {
                    self.res.node_symbols.insert(stmt.id, id);
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0201",
                        format!("undefined variable `{}`", root.name),
                        root.span,
                    ));
                }
            }
            StmtKind::Return(expr) => {
                if let Some(e) = expr {
                    self.resolve_expr(e);
                }
            }
            StmtKind::Discard(expr) | StmtKind::Expr(expr) => {
                self.resolve_expr(expr);
            }
            StmtKind::Assert { cond, message } => {
                self.resolve_expr(cond);
                if let Some(m) = message {
                    self.resolve_expr(m);
                }
            }
            StmtKind::While { cond, body } => {
                self.resolve_expr(cond);
                self.resolve_block(body);
            }
            StmtKind::For { var, iter, body } => {
                match iter {
                    ForIter::Range { start, end } => {
                        self.resolve_expr(start);
                        self.resolve_expr(end);
                    }
                    ForIter::Collection(col) => self.resolve_expr(col),
                }
                self.push_scope();
                let id = self.define_in_current_scope(
                    var.name.clone(),
                    SymbolKind::Local { mutable: false },
                    var.span,
                    true,
                );
                self.res.node_symbols.insert(stmt.id, id);
                self.resolve_block(body);
                self.pop_scope();
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn resolve_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Literal(_) | ExprKind::Error => {}
            ExprKind::Path { segments, .. } => {
                if let Some(first) = segments.first() {
                    if let Some((id, depth)) = self.lookup_with_depth(&first.name) {
                        self.res.node_symbols.insert(expr.id, id);
                        self.record_capture(id, depth);
                    } else {
                        self.diags.push(Diagnostic::error(
                            "E0201",
                            format!("undefined identifier `{}`", first.name),
                            first.span,
                        ));
                    }
                }
            }
            ExprKind::Unary { operand, .. } => self.resolve_expr(operand),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.resolve_expr(lhs);
                self.resolve_expr(rhs);
            }
            ExprKind::Call { callee, args } => {
                self.resolve_expr(callee);
                for arg in args {
                    self.resolve_expr(arg);
                }
            }
            ExprKind::MethodCall { receiver, args, .. } => {
                self.resolve_expr(receiver);
                for arg in args {
                    self.resolve_expr(arg);
                }
            }
            ExprKind::Field { receiver, .. } | ExprKind::TupleIndex { receiver, .. } => {
                self.resolve_expr(receiver);
            }
            ExprKind::StructLiteral { name, fields, .. } => {
                if let Some(id) = self.lookup(&name.name) {
                    self.res.node_symbols.insert(expr.id, id);
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0203",
                        format!("undefined struct `{}`", name.name),
                        name.span,
                    ));
                }
                for f in fields {
                    self.resolve_expr(&f.value);
                }
            }
            ExprKind::Tuple(elems) | ExprKind::ArrayLiteral(elems) => {
                for e in elems {
                    self.resolve_expr(e);
                }
            }
            ExprKind::Index { receiver, index } => {
                self.resolve_expr(receiver);
                self.resolve_expr(index);
            }
            ExprKind::Slice {
                receiver,
                start,
                end,
            } => {
                self.resolve_expr(receiver);
                self.resolve_expr(start);
                self.resolve_expr(end);
            }
            ExprKind::Closure { params, body, .. } => {
                let entry_depth = self.scopes.len();
                self.closure_stack.push((entry_depth, Vec::new()));
                self.push_scope();
                for p in params {
                    let id = self.define_in_current_scope(
                        p.name.name.clone(),
                        SymbolKind::Param,
                        p.name.span,
                        true,
                    );
                    self.res.node_symbols.insert(p.id, id);
                }
                self.resolve_expr(body);
                self.pop_scope();
                let (_, captures) = self.closure_stack.pop().unwrap();
                self.res.closure_captures.insert(expr.id, captures);
            }
            ExprKind::Cast { expr: inner, .. } | ExprKind::Try(inner) => self.resolve_expr(inner),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.resolve_expr(cond);
                self.resolve_block(then_branch);
                if let Some(eb) = else_branch {
                    self.resolve_expr(eb);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.resolve_expr(scrutinee);
                for arm in arms {
                    self.push_scope();
                    self.resolve_pattern(&arm.pattern);
                    self.resolve_expr(&arm.body);
                    self.pop_scope();
                }
            }
            ExprKind::Block(b) | ExprKind::UnsafeBlock(b) => self.resolve_block(b),
        }
    }

    fn resolve_pattern(&mut self, pat: &Pattern) {
        match &pat.kind {
            PatternKind::Wildcard
            | PatternKind::Bool(_)
            | PatternKind::Int(_)
            | PatternKind::String(_)
            | PatternKind::None => {}
            PatternKind::Some(b)
            | PatternKind::Ok(b)
            | PatternKind::Err(b)
            | PatternKind::Binding(b) => {
                if let Some(id_tok) = &b.name {
                    let sym_id = self.define_in_current_scope(
                        id_tok.name.clone(),
                        SymbolKind::Local { mutable: false },
                        id_tok.span,
                        true,
                    );
                    self.res.node_symbols.insert(b.id, sym_id);
                }
            }
            PatternKind::Variant {
                enum_name,
                bindings,
                ..
            } => {
                if let Some(sym_id) = self.lookup(&enum_name.name) {
                    self.res.node_symbols.insert(pat.id, sym_id);
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0203",
                        format!("undefined enum `{}` in match pattern", enum_name.name),
                        enum_name.span,
                    ));
                }
                for b in bindings {
                    if let Some(id_tok) = &b.name {
                        let sym_id = self.define_in_current_scope(
                            id_tok.name.clone(),
                            SymbolKind::Local { mutable: false },
                            id_tok.span,
                            true,
                        );
                        self.res.node_symbols.insert(b.id, sym_id);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_lexer::lex;
    use velo_parser::parse;
    use velo_span::FileId;

    #[test]
    fn detects_undefined_identifier_and_duplicate_function() {
        let src = r#"
fn foo() -> Unit {
    let x = unknown_var
}
fn foo() -> Unit {}
"#;
        let mut diags = DiagnosticBag::default();
        let tokens = lex(FileId(0), src, &mut diags);
        let prog = parse(&tokens, &mut diags);
        let _ = resolve_program(&prog, &mut diags);
        let codes: Vec<&str> = diags.items().iter().map(|d| d.code).collect();
        assert!(codes.contains(&"E0201"));
        assert!(codes.contains(&"E0202"));
    }
}
