//! Recursive-descent and Pratt parser with error recovery for VELO (VELO-SPEC-002).

use velo_ast::*;
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_lexer::{IntSuffix, Token, TokenKind};
use velo_span::Span;

/// Parses a lexed token stream into a VELO [`Program`], accumulating syntax diagnostics.
pub fn parse(tokens: &[Token], diags: &mut DiagnosticBag) -> Program {
    parse_with_base_id(tokens, 1, diags).0
}

/// Parses a lexed token stream starting AST [`NodeId`] allocation at `base_id`,
/// returning `(Program, next_free_id)` for globally unique IDs across multi-file builds.
pub fn parse_with_base_id(
    tokens: &[Token],
    base_id: u32,
    diags: &mut DiagnosticBag,
) -> (Program, u32) {
    let mut parser = Parser {
        tokens,
        pos: 0,
        next_id: base_id,
        allow_struct_lit: true,
        pending_gt: None,
        diags,
    };
    let prog = parser.parse_program();
    (prog, parser.next_id)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    next_id: u32,
    allow_struct_lit: bool,
    pending_gt: Option<Span>,
    diags: &'a mut DiagnosticBag,
}

impl<'a> Parser<'a> {
    fn is_at_gt(&self) -> bool {
        self.pending_gt.is_some()
            || matches!(self.peek_kind(), TokenKind::Gt | TokenKind::Shr)
    }

    fn expect_gt(&mut self) -> Option<Span> {
        if let Some(sp) = self.pending_gt.take() {
            return Some(sp);
        }
        match self.peek_kind() {
            TokenKind::Gt => Some(self.bump().span),
            TokenKind::Shr => {
                let sp = self.bump().span;
                let mid = sp.start + 1;
                self.pending_gt = Some(Span::new(sp.file, mid, sp.end));
                Some(Span::new(sp.file, sp.start, mid))
            }
            _ => self.expect(TokenKind::Gt, "`>`"),
        }
    }
    fn alloc_id(&mut self) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id += 1;
        id
    }

    fn current(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("token stream must contain Eof"))
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.current().kind
    }

    fn peek_non_newline_kind(&self) -> &TokenKind {
        let mut idx = self.pos;
        while let Some(tok) = self.tokens.get(idx) {
            if tok.kind != TokenKind::Newline {
                return &tok.kind;
            }
            idx += 1;
        }
        &TokenKind::Eof
    }

    fn bump(&mut self) -> Token {
        let tok = self.current().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek_kind(), TokenKind::Newline) {
            self.bump();
        }
    }

    fn skip_separators(&mut self) {
        while matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Semicolon) {
            self.bump();
        }
    }

    fn expect(&mut self, expected: TokenKind, label: &str) -> Option<Span> {
        if *self.peek_kind() == expected {
            Some(self.bump().span)
        } else {
            let tok = self.current().clone();
            self.diags.push(Diagnostic::error(
                "E0101",
                format!("expected {label}, found `{:?}`", tok.kind),
                tok.span,
            ));
            None
        }
    }

    fn parse_effect_segment(&mut self, label: &str) -> Option<Ident> {
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                Some(Ident { name, span })
            }
            TokenKind::KwUnsafe => {
                let span = self.bump().span;
                Some(Ident {
                    name: "unsafe".to_string(),
                    span,
                })
            }
            other => {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!("expected {label}, found `{other:?}`"),
                    span,
                ));
                None
            }
        }
    }

    fn parse_ident(&mut self, label: &str) -> Option<Ident> {
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                Some(Ident { name, span })
            }
            other => {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!("expected {label}, found `{other:?}`"),
                    span,
                ));
                None
            }
        }
    }

    fn synchronize_item(&mut self) {
        while !matches!(
            self.peek_kind(),
            TokenKind::Eof
                | TokenKind::KwPub
                | TokenKind::Hash
                | TokenKind::KwImport
                | TokenKind::KwExtern
                | TokenKind::KwFn
                | TokenKind::KwStruct
                | TokenKind::KwEnum
                | TokenKind::KwTrait
                | TokenKind::KwImpl
                | TokenKind::KwConst
                | TokenKind::KwType
        ) {
            self.bump();
        }
    }

    fn synchronize_stmt(&mut self) {
        while !matches!(
            self.peek_kind(),
            TokenKind::Eof
                | TokenKind::Newline
                | TokenKind::Semicolon
                | TokenKind::RBrace
                | TokenKind::KwLet
                | TokenKind::KwReturn
                | TokenKind::KwDiscard
                | TokenKind::KwAssert
                | TokenKind::KwIf
                | TokenKind::KwWhile
                | TokenKind::KwFor
        ) {
            self.bump();
        }
        if matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Semicolon) {
            self.bump();
        }
    }

    fn parse_program(&mut self) -> Program {
        let mut items = Vec::new();
        self.skip_separators();
        while *self.peek_kind() != TokenKind::Eof {
            if let Some(item) = self.parse_item() {
                items.push(item);
            } else {
                self.synchronize_item();
            }
            self.skip_separators();
        }
        Program { items }
    }

    fn parse_item(&mut self) -> Option<Item> {
        let mut is_repr_c = false;
        let mut attr_span = None;
        if *self.peek_kind() == TokenKind::Hash {
            let hs = self.bump().span;
            self.expect(TokenKind::LBracket, "`[` after `#`")?;
            let attr = self.parse_ident("attribute name (`repr`)")?;
            if attr.name != "repr" {
                self.diags.push(Diagnostic::error(
                    "E0602",
                    format!(
                        "unsupported attribute `#[{}]` (only `#[repr(C)]` is supported in VELO v0.3)",
                        attr.name
                    ),
                    attr.span,
                ));
            }
            self.expect(TokenKind::LParen, "`(` after `repr`")?;
            let layout = self.parse_ident("representation name (`C`)")?;
            if layout.name != "C" {
                self.diags.push(Diagnostic::error(
                    "E0602",
                    format!(
                        "unsupported `#[repr({})]` layout (only `#[repr(C)]` is supported)",
                        layout.name
                    ),
                    layout.span,
                ));
            }
            self.expect(TokenKind::RParen, "`)` after `repr(C)`")?;
            let end_s = self.expect(TokenKind::RBracket, "`]` after attribute")?;
            is_repr_c = true;
            attr_span = Some(hs.merge(end_s));
            self.skip_separators();
        }
        let is_pub = if *self.peek_kind() == TokenKind::KwPub {
            self.bump();
            true
        } else {
            false
        };
        if is_repr_c && *self.peek_kind() != TokenKind::KwStruct {
            self.diags.push(Diagnostic::error(
                "E0602",
                "`#[repr(C)]` attribute is only valid on `struct` declarations",
                attr_span.unwrap_or(self.current().span),
            ));
        }
        match self.peek_kind() {
            TokenKind::KwImport => {
                if is_pub {
                    self.diags.push(Diagnostic::error(
                        "E0101",
                        "`import` declarations cannot be marked `pub` in VELO v0.2",
                        self.current().span,
                    ));
                }
                self.parse_import().map(Item::Import)
            }
            TokenKind::KwFn => self.parse_function(is_pub, None).map(Item::Function),
            TokenKind::KwExtern => self.parse_extern_item(is_pub),
            TokenKind::KwStruct => self.parse_struct(is_pub, is_repr_c).map(Item::Struct),
            TokenKind::KwEnum => self.parse_enum(is_pub).map(Item::Enum),
            TokenKind::KwTrait => self.parse_trait(is_pub).map(Item::Trait),
            TokenKind::KwImpl => {
                if is_pub {
                    self.diags.push(Diagnostic::error(
                        "E0101",
                        "`impl` blocks cannot be marked `pub`; mark individual methods `pub` instead",
                        self.current().span,
                    ));
                }
                self.parse_impl().map(Item::Impl)
            }
            TokenKind::KwConst => self.parse_const(is_pub).map(Item::Const),
            TokenKind::KwType => self.parse_type_alias(is_pub).map(Item::TypeAlias),
            other => {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!("expected top-level item (`import`, `fn`, `struct`, `enum`, `impl`, `const`, `type`), found `{other:?}`"),
                    span,
                ));
                self.bump();
                None
            }
        }
    }

    fn parse_import(&mut self) -> Option<ImportDecl> {
        let start = self.bump().span; // 'import'
        let first = self.parse_ident("module name")?;
        let mut end = first.span;
        let mut path = vec![first];
        while *self.peek_kind() == TokenKind::ColonColon {
            self.bump();
            let seg = self.parse_ident("module path segment")?;
            end = seg.span;
            path.push(seg);
        }

        let spec = if *self.peek_kind() == TokenKind::LBrace {
            self.bump();
            self.skip_newlines();
            let mut symbols = Vec::new();
            while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                if let Some(sym) = self.parse_ident("imported symbol name") {
                    symbols.push(sym);
                } else {
                    break;
                }
                self.skip_newlines();
                if *self.peek_kind() == TokenKind::Comma {
                    self.bump();
                    self.skip_newlines();
                } else {
                    break;
                }
            }
            if let Some(rb) = self.expect(TokenKind::RBrace, "`}`") {
                end = rb;
            }
            ImportSpec::Symbols(symbols)
        } else if *self.peek_kind() == TokenKind::KwAs {
            self.bump();
            let alias = self.parse_ident("module alias")?;
            end = alias.span;
            ImportSpec::Module { alias: Some(alias) }
        } else {
            ImportSpec::Module { alias: None }
        };

        Some(ImportDecl {
            id: self.alloc_id(),
            path,
            spec,
            span: start.merge(end),
        })
    }

    fn parse_trait(&mut self, is_pub: bool) -> Option<TraitDecl> {
        let start = self.bump().span; // 'trait'
        let name = self.parse_ident("trait name")?;
        let type_params = self.parse_type_params();
        self.skip_newlines();
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_separators();
        let mut methods = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            if *self.peek_kind() == TokenKind::KwFn {
                let fn_start = self.bump().span;
                let m_name = self.parse_ident("trait method name")?;
                let params = self.parse_param_list()?;
                let (return_type, mut m_end) = if *self.peek_kind() == TokenKind::Arrow {
                    self.bump();
                    let rt = self.parse_type_expr()?;
                    let sp = rt.span;
                    (Some(rt), sp)
                } else {
                    (None, m_name.span)
                };
                let (effects, eff_end) = self.parse_effects_clause()?;
                if let Some(ee) = eff_end {
                    m_end = ee;
                }
                methods.push(TraitMethodSig {
                    id: self.alloc_id(),
                    name: m_name,
                    params,
                    return_type,
                    effects,
                    span: fn_start.merge(m_end),
                });
            } else {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!(
                        "expected method signature `fn` inside `trait` block, found `{:?}`",
                        self.peek_kind()
                    ),
                    span,
                ));
                self.bump();
            }
            self.skip_separators();
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Some(TraitDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            type_params,
            methods,
            span: start.merge(end),
        })
    }

    fn parse_impl(&mut self) -> Option<ImplDecl> {
        let start = self.bump().span; // 'impl'
        let type_params = self.parse_type_params();
        let first = self.parse_ident("type or trait name after `impl`")?;
        let (trait_name, target, target_type_args) = if *self.peek_kind() == TokenKind::KwFor {
            self.bump(); // 'for'
            let target = self.parse_ident("target type name after `for`")?;
            let args = self.parse_optional_type_args();
            (Some(first), target, args)
        } else {
            let args = self.parse_optional_type_args();
            (None, first, args)
        };
        self.skip_newlines();
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_separators();
        let mut methods = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let m_pub = if *self.peek_kind() == TokenKind::KwPub {
                self.bump();
                true
            } else {
                false
            };
            if *self.peek_kind() == TokenKind::KwFn {
                if let Some(m) = self.parse_function(m_pub, None) {
                    methods.push(m);
                } else {
                    self.synchronize_item();
                }
            } else {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!("expected method `fn` inside `impl` block, found `{:?}`", self.peek_kind()),
                    span,
                ));
                self.bump();
            }
            self.skip_separators();
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Some(ImplDecl {
            id: self.alloc_id(),
            type_params,
            trait_name,
            target,
            target_type_args,
            methods,
            span: start.merge(end),
        })
    }

    fn parse_optional_type_args(&mut self) -> Vec<TypeArg> {
        let mut args = Vec::new();
        if *self.peek_kind() != TokenKind::Lt {
            return args;
        }
        self.bump(); // '<'
        self.skip_newlines();
        while !self.is_at_gt() && *self.peek_kind() != TokenKind::Eof {
            match self.peek_kind().clone() {
                TokenKind::IntLiteral { raw, radix, .. } => {
                    let s = self.bump().span;
                    let val = u64::from_str_radix(&raw, radix).unwrap_or(0);
                    args.push(TypeArg::IntConst(val, s));
                }
                _ => {
                    if let Some(t) = self.parse_type_expr() {
                        args.push(TypeArg::Type(t));
                    } else {
                        break;
                    }
                }
            }
            self.skip_newlines();
            if !self.is_at_gt() && *self.peek_kind() == TokenKind::Comma {
                self.bump();
                self.skip_newlines();
            } else {
                break;
            }
        }
        let _ = self.expect_gt();
        args
    }

    fn parse_type_params(&mut self) -> Vec<TypeParam> {
        let mut params = Vec::new();
        if *self.peek_kind() != TokenKind::Lt {
            return params;
        }
        self.bump(); // '<'
        self.skip_newlines();
        while !self.is_at_gt() && *self.peek_kind() != TokenKind::Eof {
            if let Some(name) = self.parse_ident("type parameter") {
                let mut end = name.span;
                let mut bounds = Vec::new();
                if *self.peek_kind() == TokenKind::Colon {
                    self.bump();
                    self.skip_newlines();
                    if let Some(b) = self.parse_ident("trait bound") {
                        end = b.span;
                        bounds.push(b);
                        while *self.peek_kind() == TokenKind::Plus {
                            self.bump();
                            self.skip_newlines();
                            if let Some(next_b) = self.parse_ident("trait bound after `+`") {
                                end = next_b.span;
                                bounds.push(next_b);
                            } else {
                                break;
                            }
                        }
                    }
                }
                let span = name.span.merge(end);
                params.push(TypeParam { name, bounds, span });
            } else {
                break;
            }
            self.skip_newlines();
            if !self.is_at_gt() && *self.peek_kind() == TokenKind::Comma {
                self.bump();
                self.skip_newlines();
            } else {
                break;
            }
        }
        let _ = self.expect_gt();
        params
    }

    fn parse_param_list(&mut self) -> Option<Vec<Param>> {
        self.expect(TokenKind::LParen, "`(`")?;
        self.skip_newlines();
        let mut params = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
            // Method receiver syntax: `self`, `&self`, `&mut self` (VELO-SPEC-010)
            let is_ref_self = *self.peek_kind() == TokenKind::Amp;
            let is_bare_self = matches!(self.peek_kind(), TokenKind::Ident(s) if s == "self")
                && matches!(
                    self.tokens.get(self.pos + 1).map(|t| &t.kind),
                    Some(TokenKind::Comma | TokenKind::RParen | TokenKind::Newline)
                );
            if is_ref_self || is_bare_self {
                let p_start = self.current().span;
                let (receiver, self_ident) = if is_ref_self {
                    self.bump(); // '&'
                    let mutable = if *self.peek_kind() == TokenKind::KwMut {
                        self.bump();
                        true
                    } else {
                        false
                    };
                    let id = self.parse_ident("`self`")?;
                    if id.name != "self" {
                        self.diags.push(Diagnostic::error(
                            "E0101",
                            format!("expected `self` in receiver parameter, found `{}`", id.name),
                            id.span,
                        ));
                    }
                    (
                        if mutable {
                            ReceiverKind::RefMut
                        } else {
                            ReceiverKind::Ref
                        },
                        id,
                    )
                } else {
                    let id = self.parse_ident("`self`")?;
                    (ReceiverKind::Value, id)
                };
                let p_span = p_start.merge(self_ident.span);
                let self_ty_named = TypeExpr {
                    id: self.alloc_id(),
                    kind: TypeExprKind::Named {
                        path: vec![Ident {
                            name: "Self".to_string(),
                            span: self_ident.span,
                        }],
                        args: Vec::new(),
                    },
                    span: self_ident.span,
                };
                let p_ty = match receiver {
                    ReceiverKind::Value | ReceiverKind::None => self_ty_named,
                    ReceiverKind::Ref => TypeExpr {
                        id: self.alloc_id(),
                        kind: TypeExprKind::Reference {
                            mutable: false,
                            inner: Box::new(self_ty_named),
                        },
                        span: p_span,
                    },
                    ReceiverKind::RefMut => TypeExpr {
                        id: self.alloc_id(),
                        kind: TypeExprKind::Reference {
                            mutable: true,
                            inner: Box::new(self_ty_named),
                        },
                        span: p_span,
                    },
                };
                params.push(Param {
                    id: self.alloc_id(),
                    name: self_ident,
                    ty: p_ty,
                    receiver,
                    span: p_span,
                });
            } else {
                let p_name = self.parse_ident("parameter name")?;
                self.expect(TokenKind::Colon, "`:`")?;
                let p_ty = self.parse_type_expr()?;
                let p_span = p_name.span.merge(p_ty.span);
                params.push(Param {
                    id: self.alloc_id(),
                    name: p_name,
                    ty: p_ty,
                    receiver: ReceiverKind::None,
                    span: p_span,
                });
            }
            self.skip_newlines();
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
                self.skip_newlines();
            } else {
                break;
            }
        }
        self.expect(TokenKind::RParen, "`)`")?;
        Some(params)
    }

    fn parse_effects_clause(&mut self) -> Option<(Vec<EffectPath>, Option<Span>)> {
        let mut effects = Vec::new();
        let mut end_span = None;
        if *self.peek_kind() == TokenKind::KwEffects {
            self.bump();
            self.expect(TokenKind::LBracket, "`[` after `effects`")?;
            self.skip_newlines();
            while !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
                let first = self.parse_effect_segment("effect name")?;
                let mut segs = vec![first.name];
                let mut eff_span = first.span;
                while *self.peek_kind() == TokenKind::Dot {
                    self.bump();
                    let next = self.parse_effect_segment("effect segment")?;
                    eff_span = eff_span.merge(next.span);
                    segs.push(next.name);
                }
                effects.push(EffectPath {
                    segments: segs,
                    span: eff_span,
                });
                self.skip_newlines();
                if *self.peek_kind() == TokenKind::Comma {
                    self.bump();
                    self.skip_newlines();
                } else {
                    break;
                }
            }
            end_span = self.expect(TokenKind::RBracket, "`]`");
        }
        Some((effects, end_span))
    }

    fn parse_extern_item(&mut self, is_pub: bool) -> Option<Item> {
        let start = self.bump().span; // 'extern'
        let (abi, abi_span) = match self.peek_kind().clone() {
            TokenKind::StringLiteral(s) => {
                let sp = self.bump().span;
                (s, sp)
            }
            other => {
                let sp = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!(
                        "expected ABI string literal (e.g. `\"C\"`) after `extern`, found `{other:?}`"
                    ),
                    sp,
                ));
                return None;
            }
        };
        self.skip_newlines();
        match self.peek_kind() {
            TokenKind::KwFn => self
                .parse_function(is_pub, Some((abi, abi_span)))
                .map(Item::Function),
            TokenKind::LBrace => {
                self.bump(); // '{'
                self.skip_separators();
                let mut functions = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                    let fn_pub = if *self.peek_kind() == TokenKind::KwPub {
                        self.bump();
                        true
                    } else {
                        is_pub
                    };
                    if *self.peek_kind() != TokenKind::KwFn {
                        let sp = self.current().span;
                        self.diags.push(Diagnostic::error(
                            "E0101",
                            format!(
                                "expected `fn` declaration inside `extern` block, found `{:?}`",
                                self.peek_kind()
                            ),
                            sp,
                        ));
                        self.bump();
                        self.skip_separators();
                        continue;
                    }
                    let fn_start = self.bump().span; // 'fn'
                    let name = self.parse_ident("extern function name")?;
                    self.expect(TokenKind::LParen, "`(`")?;
                    self.skip_newlines();
                    let mut params = Vec::new();
                    while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                        let p_name = self.parse_ident("parameter name")?;
                        self.expect(TokenKind::Colon, "`:`")?;
                        let p_ty = self.parse_type_expr()?;
                        let p_span = p_name.span.merge(p_ty.span);
                        params.push(Param {
                            id: self.alloc_id(),
                            name: p_name,
                            ty: p_ty,
                            receiver: ReceiverKind::None,
                            span: p_span,
                        });
                        self.skip_newlines();
                        if *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                            self.skip_newlines();
                        } else {
                            break;
                        }
                    }
                    let rparen = self.expect(TokenKind::RParen, "`)`")?;
                    let (return_type, fn_end) = if *self.peek_kind() == TokenKind::Arrow {
                        self.bump();
                        let rt = self.parse_type_expr()?;
                        let end = rt.span;
                        (Some(rt), end)
                    } else {
                        (None, rparen)
                    };
                    functions.push(ExternFnDecl {
                        id: self.alloc_id(),
                        is_pub: fn_pub,
                        name,
                        link_name: None,
                        params,
                        return_type,
                        span: fn_start.merge(fn_end),
                    });
                    self.skip_separators();
                }
                let end = self.expect(TokenKind::RBrace, "`}`")?;
                Some(Item::ExternBlock(ExternBlockDecl {
                    id: self.alloc_id(),
                    is_pub,
                    abi,
                    abi_span,
                    functions,
                    span: start.merge(end),
                }))
            }
            other => {
                let sp = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!("expected `{{` or `fn` after `extern \"{abi}\"`, found `{other:?}`"),
                    sp,
                ));
                None
            }
        }
    }

    fn parse_function(&mut self, is_pub: bool, extern_abi: Option<(String, Span)>) -> Option<FunctionDecl> {
        let start = self.bump().span; // 'fn'
        let name = self.parse_ident("function name")?;
        let type_params = self.parse_type_params();
        let params = self.parse_param_list()?;

        let return_type = if *self.peek_kind() == TokenKind::Arrow {
            self.bump();
            Some(self.parse_type_expr()?)
        } else {
            None
        };

        let (effects, _) = self.parse_effects_clause()?;

        self.skip_newlines();
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(FunctionDecl {
            id: self.alloc_id(),
            is_pub,
            extern_abi,
            link_name: None,
            name,
            type_params,
            params,
            return_type,
            effects,
            body,
            span,
        })
    }

    fn parse_struct(&mut self, is_pub: bool, is_repr_c: bool) -> Option<StructDecl> {
        let start = self.bump().span;
        let name = self.parse_ident("struct name")?;
        let type_params = self.parse_type_params();
        self.skip_newlines();
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_separators();
        let mut fields = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let f_pub = if *self.peek_kind() == TokenKind::KwPub {
                self.bump();
                true
            } else {
                false
            };
            let f_name = self.parse_ident("field name")?;
            self.expect(TokenKind::Colon, "`:`")?;
            let f_ty = self.parse_type_expr()?;
            let f_span = f_name.span.merge(f_ty.span);
            fields.push(FieldDecl {
                is_pub: f_pub,
                name: f_name,
                ty: f_ty,
                span: f_span,
            });
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            }
            self.skip_separators();
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Some(StructDecl {
            id: self.alloc_id(),
            is_pub,
            is_repr_c,
            name,
            type_params,
            fields,
            span: start.merge(end),
        })
    }

    fn parse_enum(&mut self, is_pub: bool) -> Option<EnumDecl> {
        let start = self.bump().span;
        let name = self.parse_ident("enum name")?;
        let type_params = self.parse_type_params();
        self.skip_newlines();
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_separators();
        let mut variants = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let v_name = self.parse_ident("variant name")?;
            let mut v_span = v_name.span;
            let mut fields = Vec::new();
            if *self.peek_kind() == TokenKind::LParen {
                self.bump();
                while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                    fields.push(self.parse_type_expr()?);
                    if *self.peek_kind() == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                if let Some(end_p) = self.expect(TokenKind::RParen, "`)`") {
                    v_span = v_span.merge(end_p);
                }
            }
            variants.push(VariantDecl {
                name: v_name,
                fields,
                span: v_span,
            });
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            }
            self.skip_separators();
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Some(EnumDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            type_params,
            variants,
            span: start.merge(end),
        })
    }

    fn parse_const(&mut self, is_pub: bool) -> Option<ConstDecl> {
        let start = self.bump().span;
        let name = self.parse_ident("constant name")?;
        self.expect(TokenKind::Colon, "`:`")?;
        let ty = self.parse_type_expr()?;
        self.expect(TokenKind::Eq, "`=`")?;
        let value = self.parse_expr(0);
        let span = start.merge(value.span);
        Some(ConstDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            ty,
            value,
            span,
        })
    }

    fn parse_type_alias(&mut self, is_pub: bool) -> Option<TypeAliasDecl> {
        let start = self.bump().span;
        let name = self.parse_ident("type alias name")?;
        let type_params = self.parse_type_params();
        self.expect(TokenKind::Eq, "`=`")?;
        let target = self.parse_type_expr()?;
        let span = start.merge(target.span);
        Some(TypeAliasDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            type_params,
            target,
            span,
        })
    }

    fn parse_type_expr(&mut self) -> Option<TypeExpr> {
        match self.peek_kind().clone() {
            TokenKind::Amp => {
                let start = self.bump().span;
                let mutable = if *self.peek_kind() == TokenKind::KwMut {
                    self.bump();
                    true
                } else {
                    false
                };
                if *self.peek_kind() == TokenKind::LBracket {
                    self.bump(); // '['
                    let elem = self.parse_type_expr()?;
                    let end = self.expect(TokenKind::RBracket, "`]`")?;
                    return Some(TypeExpr {
                        id: self.alloc_id(),
                        kind: if mutable {
                            TypeExprKind::MutSlice(Box::new(elem))
                        } else {
                            TypeExprKind::Slice(Box::new(elem))
                        },
                        span: start.merge(end),
                    });
                }
                let inner = self.parse_type_expr()?;
                let span = start.merge(inner.span);
                Some(TypeExpr {
                    id: self.alloc_id(),
                    kind: TypeExprKind::Reference {
                        mutable,
                        inner: Box::new(inner),
                    },
                    span,
                })
            }
            TokenKind::Star => {
                let start = self.bump().span;
                let mutable = match self.peek_kind() {
                    TokenKind::KwConst => {
                        self.bump();
                        false
                    }
                    TokenKind::KwMut => {
                        self.bump();
                        true
                    }
                    _ => {
                        let sp = self.current().span;
                        self.diags.push(Diagnostic::error(
                            "E0101",
                            "expected `const` or `mut` after `*` in raw pointer type (`*const T` or `*mut T`)",
                            sp,
                        ));
                        return None;
                    }
                };
                let inner = self.parse_type_expr()?;
                let span = start.merge(inner.span);
                Some(TypeExpr {
                    id: self.alloc_id(),
                    kind: TypeExprKind::RawPtr {
                        mutable,
                        inner: Box::new(inner),
                    },
                    span,
                })
            }
            TokenKind::KwFn => {
                let start = self.bump().span;
                self.expect(TokenKind::LParen, "`(` after `fn`")?;
                let mut params = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                    params.push(self.parse_type_expr()?);
                    if *self.peek_kind() == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let rparen = self.expect(TokenKind::RParen, "`)`")?;
                let (return_type, end) = if *self.peek_kind() == TokenKind::Arrow {
                    self.bump();
                    let rt = self.parse_type_expr()?;
                    let sp = rt.span;
                    (rt, sp)
                } else {
                    let unit_te = TypeExpr {
                        id: self.alloc_id(),
                        kind: TypeExprKind::Named {
                            path: vec![Ident {
                                name: "Unit".to_string(),
                                span: rparen,
                            }],
                            args: Vec::new(),
                        },
                        span: rparen,
                    };
                    (unit_te, rparen)
                };
                Some(TypeExpr {
                    id: self.alloc_id(),
                    kind: TypeExprKind::Fn {
                        params,
                        return_type: Box::new(return_type),
                    },
                    span: start.merge(end),
                })
            }
            TokenKind::LParen => {
                let start = self.bump().span;
                let mut elems = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                    elems.push(self.parse_type_expr()?);
                    if *self.peek_kind() == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let end = self.expect(TokenKind::RParen, "`)`")?;
                Some(TypeExpr {
                    id: self.alloc_id(),
                    kind: TypeExprKind::Tuple(elems),
                    span: start.merge(end),
                })
            }
            TokenKind::Ident(_) => {
                let first = self.parse_ident("type name")?;
                let mut span = first.span;
                let mut path = vec![first];
                while *self.peek_kind() == TokenKind::ColonColon {
                    self.bump();
                    let seg = self.parse_ident("path segment")?;
                    span = span.merge(seg.span);
                    path.push(seg);
                }
                let mut args = Vec::new();
                if *self.peek_kind() == TokenKind::Lt {
                    self.bump();
                    while !self.is_at_gt() && *self.peek_kind() != TokenKind::Eof {
                        match self.peek_kind().clone() {
                            TokenKind::IntLiteral { raw, radix, .. } => {
                                let s = self.bump().span;
                                let val = u64::from_str_radix(&raw, radix).unwrap_or(0);
                                args.push(TypeArg::IntConst(val, s));
                            }
                            _ => {
                                let t = self.parse_type_expr()?;
                                args.push(TypeArg::Type(t));
                            }
                        }
                        if !self.is_at_gt() && *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    if let Some(gt_span) = self.expect_gt() {
                        span = span.merge(gt_span);
                    }
                }
                Some(TypeExpr {
                    id: self.alloc_id(),
                    kind: TypeExprKind::Named { path, args },
                    span,
                })
            }
            other => {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0103",
                    format!("expected type expression, found `{other:?}`"),
                    span,
                ));
                None
            }
        }
    }

    fn parse_block(&mut self) -> Option<Block> {
        let start = self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_separators();
        let mut stmts = Vec::new();
        let mut tail = None;

        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let before = self.pos;
            match self.peek_kind() {
                TokenKind::KwLet => {
                    if let Some(s) = self.parse_let_stmt() {
                        stmts.push(s);
                    } else {
                        self.synchronize_stmt();
                    }
                }
                TokenKind::KwReturn => {
                    if let Some(s) = self.parse_return_stmt() {
                        stmts.push(s);
                    } else {
                        self.synchronize_stmt();
                    }
                }
                TokenKind::KwDiscard => {
                    if let Some(s) = self.parse_discard_stmt() {
                        stmts.push(s);
                    } else {
                        self.synchronize_stmt();
                    }
                }
                TokenKind::KwAssert => {
                    if let Some(s) = self.parse_assert_stmt() {
                        stmts.push(s);
                    } else {
                        self.synchronize_stmt();
                    }
                }
                TokenKind::KwWhile => {
                    if let Some(s) = self.parse_while_stmt() {
                        stmts.push(s);
                    } else {
                        self.synchronize_stmt();
                    }
                }
                TokenKind::KwFor => {
                    if let Some(s) = self.parse_for_stmt() {
                        stmts.push(s);
                    } else {
                        self.synchronize_stmt();
                    }
                }
                TokenKind::KwBreak => {
                    let sp = self.bump().span;
                    stmts.push(Stmt {
                        id: self.alloc_id(),
                        kind: StmtKind::Break,
                        span: sp,
                    });
                }
                TokenKind::KwContinue => {
                    let sp = self.bump().span;
                    stmts.push(Stmt {
                        id: self.alloc_id(),
                        kind: StmtKind::Continue,
                        span: sp,
                    });
                }
                _ => {
                    let expr = self.parse_expr(0);
                    if *self.peek_kind() == TokenKind::Eq {
                        self.bump();
                        let rhs = self.parse_expr(0);
                        let span = expr.span.merge(rhs.span);
                        if let Some(target) = expr_to_assign_target(expr) {
                            stmts.push(Stmt {
                                id: self.alloc_id(),
                                kind: StmtKind::Assign { target, value: rhs },
                                span,
                            });
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0101",
                                "invalid assignment target; expected variable or field/tuple access",
                                span,
                            ));
                        }
                    } else {
                        let has_explicit_sep =
                            matches!(self.peek_kind(), TokenKind::Semicolon);
                        if !has_explicit_sep
                            && *self.peek_non_newline_kind() == TokenKind::RBrace
                        {
                            // Tail expression of block if no trailing semicolon
                            self.skip_newlines();
                            tail = Some(Box::new(expr));
                            break;
                        }
                        let span = expr.span;
                        stmts.push(Stmt {
                            id: self.alloc_id(),
                            kind: StmtKind::Expr(expr),
                            span,
                        });
                    }
                }
            }

            if self.pos == before {
                self.bump();
            }
            self.skip_separators();
        }

        let end = self
            .expect(TokenKind::RBrace, "`}`")
            .unwrap_or(self.current().span);
        Some(Block {
            id: self.alloc_id(),
            stmts,
            tail,
            span: start.merge(end),
        })
    }

    fn parse_let_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span; // 'let'
        let mutable = if *self.peek_kind() == TokenKind::KwMut {
            self.bump();
            true
        } else {
            false
        };
        let name = if *self.peek_kind() == TokenKind::Underscore {
            self.bump();
            None
        } else {
            Some(self.parse_ident("variable name")?)
        };
        let ty = if *self.peek_kind() == TokenKind::Colon {
            self.bump();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        self.expect(TokenKind::Eq, "`=`")?;
        let init = self.parse_expr(0);
        let span = start.merge(init.span);
        Some(Stmt {
            id: self.alloc_id(),
            kind: StmtKind::Let {
                mutable,
                name,
                ty,
                init,
            },
            span,
        })
    }

    fn parse_return_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span; // 'return'
        let value = if matches!(
            self.peek_kind(),
            TokenKind::Newline | TokenKind::Semicolon | TokenKind::RBrace | TokenKind::Eof
        ) {
            None
        } else {
            Some(self.parse_expr(0))
        };
        let span = value
            .as_ref()
            .map(|e| start.merge(e.span))
            .unwrap_or(start);
        Some(Stmt {
            id: self.alloc_id(),
            kind: StmtKind::Return(value),
            span,
        })
    }

    fn parse_discard_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span; // 'discard'
        let expr = if *self.peek_kind() == TokenKind::LParen {
            self.bump();
            self.skip_newlines();
            let e = self.parse_expr(0);
            self.skip_newlines();
            let _ = self.expect(TokenKind::RParen, "`)`");
            e
        } else {
            self.parse_expr(0)
        };
        let span = start.merge(expr.span);
        Some(Stmt {
            id: self.alloc_id(),
            kind: StmtKind::Discard(expr),
            span,
        })
    }

    fn parse_assert_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span; // 'assert'
        self.expect(TokenKind::LParen, "`(` after `assert`")?;
        self.skip_newlines();
        let cond = self.parse_expr(0);
        self.skip_newlines();
        let message = if *self.peek_kind() == TokenKind::Comma {
            self.bump();
            self.skip_newlines();
            Some(self.parse_expr(0))
        } else {
            None
        };
        self.skip_newlines();
        let end = self
            .expect(TokenKind::RParen, "`)`")
            .unwrap_or(cond.span);
        Some(Stmt {
            id: self.alloc_id(),
            kind: StmtKind::Assert { cond, message },
            span: start.merge(end),
        })
    }

    fn parse_while_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span; // 'while'
        let prev = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let cond = self.parse_expr(0);
        self.allow_struct_lit = prev;
        self.skip_newlines();
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(Stmt {
            id: self.alloc_id(),
            kind: StmtKind::While { cond, body },
            span,
        })
    }

    fn parse_for_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span; // 'for'
        let var = self.parse_ident("loop variable name")?;
        self.expect(TokenKind::KwIn, "`in` after loop variable")?;
        let prev = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let first = self.parse_expr(0);
        let iter = if *self.peek_kind() == TokenKind::DotDot {
            self.bump();
            let end_expr = self.parse_expr(0);
            ForIter::Range {
                start: first,
                end: end_expr,
            }
        } else {
            ForIter::Collection(first)
        };
        self.allow_struct_lit = prev;
        self.skip_newlines();
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(Stmt {
            id: self.alloc_id(),
            kind: StmtKind::For { var, iter, body },
            span,
        })
    }

    fn parse_expr(&mut self, min_prec: u8) -> Expr {
        let mut lhs = self.parse_prefix();

        loop {
            // Allow multiline fluent method/field chaining (`expr\n  .method()`)
            if *self.peek_kind() == TokenKind::Newline
                && *self.peek_non_newline_kind() == TokenKind::Dot
            {
                self.skip_newlines();
            }

            // Postfix operators: call, method/field, `?`, `as`
            match self.peek_kind() {
                TokenKind::LParen => {
                    self.bump();
                    self.skip_newlines();
                    let prev_allow = self.allow_struct_lit;
                    self.allow_struct_lit = true;
                    let mut args = Vec::new();
                    while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                        args.push(self.parse_expr(0));
                        self.skip_newlines();
                        if *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                            self.skip_newlines();
                        } else {
                            break;
                        }
                    }
                    self.allow_struct_lit = prev_allow;
                    let end = self
                        .expect(TokenKind::RParen, "`)`")
                        .unwrap_or(lhs.span);
                    let span = lhs.span.merge(end);
                    lhs = Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Call {
                            callee: Box::new(lhs),
                            args,
                        },
                        span,
                    };
                    continue;
                }
                TokenKind::Dot => {
                    self.bump();
                    // Tuple indexing: `.0`, `.1`, and chained `.0.1` lexed as DecimalLiteral("0.1")
                    match self.peek_kind().clone() {
                        TokenKind::IntLiteral {
                            raw,
                            radix: 10,
                            suffix: None,
                        } => {
                            let idx_span = self.bump().span;
                            let idx = raw.parse::<usize>().unwrap_or(usize::MAX);
                            let span = lhs.span.merge(idx_span);
                            lhs = Expr {
                                id: self.alloc_id(),
                                kind: ExprKind::TupleIndex {
                                    receiver: Box::new(lhs),
                                    index: idx,
                                    index_span: idx_span,
                                },
                                span,
                            };
                            continue;
                        }
                        TokenKind::DecimalLiteral(raw)
                            if raw.split_once('.').is_some_and(|(a, b)| {
                                a.parse::<usize>().is_ok() && b.parse::<usize>().is_ok()
                            }) =>
                        {
                            let idx_span = self.bump().span;
                            let (a, b) = raw.split_once('.').unwrap();
                            let i1 = a.parse::<usize>().unwrap();
                            let i2 = b.parse::<usize>().unwrap();
                            let span1 = lhs.span.merge(idx_span);
                            lhs = Expr {
                                id: self.alloc_id(),
                                kind: ExprKind::TupleIndex {
                                    receiver: Box::new(lhs),
                                    index: i1,
                                    index_span: idx_span,
                                },
                                span: span1,
                            };
                            lhs = Expr {
                                id: self.alloc_id(),
                                kind: ExprKind::TupleIndex {
                                    receiver: Box::new(lhs),
                                    index: i2,
                                    index_span: idx_span,
                                },
                                span: span1,
                            };
                            continue;
                        }
                        _ => {}
                    }
                    let member = if *self.peek_kind() == TokenKind::KwDiscard {
                        let span = self.bump().span;
                        Some(Ident {
                            name: "discard".to_string(),
                            span,
                        })
                    } else {
                        self.parse_ident("method or field name")
                    };
                    if let Some(member) = member {
                        if *self.peek_kind() == TokenKind::LParen {
                            self.bump();
                            self.skip_newlines();
                            let prev_allow = self.allow_struct_lit;
                            self.allow_struct_lit = true;
                            let mut args = Vec::new();
                            while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                                args.push(self.parse_expr(0));
                                self.skip_newlines();
                                if *self.peek_kind() == TokenKind::Comma {
                                    self.bump();
                                    self.skip_newlines();
                                } else {
                                    break;
                                }
                            }
                            self.allow_struct_lit = prev_allow;
                            let end = self
                                .expect(TokenKind::RParen, "`)`")
                                .unwrap_or(member.span);
                            let span = lhs.span.merge(end);
                            lhs = Expr {
                                id: self.alloc_id(),
                                kind: ExprKind::MethodCall {
                                    receiver: Box::new(lhs),
                                    method: member,
                                    args,
                                },
                                span,
                            };
                        } else {
                            let span = lhs.span.merge(member.span);
                            lhs = Expr {
                                id: self.alloc_id(),
                                kind: ExprKind::Field {
                                    receiver: Box::new(lhs),
                                    field: member,
                                },
                                span,
                            };
                        }
                    }
                    continue;
                }
                TokenKind::LBracket => {
                    self.bump();
                    self.skip_newlines();
                    let prev_allow = self.allow_struct_lit;
                    self.allow_struct_lit = true;
                    let first = self.parse_expr(0);
                    let is_slice = if *self.peek_kind() == TokenKind::DotDot {
                        self.bump();
                        Some(self.parse_expr(0))
                    } else {
                        None
                    };
                    self.allow_struct_lit = prev_allow;
                    self.skip_newlines();
                    let end = self
                        .expect(TokenKind::RBracket, "`]`")
                        .unwrap_or(first.span);
                    let span = lhs.span.merge(end);
                    lhs = if let Some(slice_end) = is_slice {
                        Expr {
                            id: self.alloc_id(),
                            kind: ExprKind::Slice {
                                receiver: Box::new(lhs),
                                start: Box::new(first),
                                end: Box::new(slice_end),
                            },
                            span,
                        }
                    } else {
                        Expr {
                            id: self.alloc_id(),
                            kind: ExprKind::Index {
                                receiver: Box::new(lhs),
                                index: Box::new(first),
                            },
                            span,
                        }
                    };
                    continue;
                }
                TokenKind::Question => {
                    let q_span = self.bump().span;
                    let span = lhs.span.merge(q_span);
                    lhs = Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Try(Box::new(lhs)),
                        span,
                    };
                    continue;
                }
                TokenKind::KwAs if min_prec <= 7 => {
                    self.bump();
                    if let Some(target) = self.parse_type_expr() {
                        let span = lhs.span.merge(target.span);
                        lhs = Expr {
                            id: self.alloc_id(),
                            kind: ExprKind::Cast {
                                expr: Box::new(lhs),
                                target,
                            },
                            span,
                        };
                    }
                    continue;
                }
                _ => {}
            }

            // Binary operators
            let Some((op, prec)) = infix_op(self.peek_kind()) else {
                break;
            };
            if prec < min_prec {
                break;
            }
            self.bump();
            self.skip_newlines(); // allow multiline continuation after binary operator
            let rhs = self.parse_expr(prec + 1);
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.alloc_id(),
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }

        lhs
    }

    fn parse_prefix(&mut self) -> Expr {
        match self.peek_kind().clone() {
            TokenKind::Minus => {
                let start = self.bump().span;
                let operand = self.parse_expr(11);
                let span = start.merge(operand.span);
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Unary {
                        op: UnaryOp::Neg,
                        operand: Box::new(operand),
                    },
                    span,
                }
            }
            TokenKind::Bang => {
                let start = self.bump().span;
                let operand = self.parse_expr(11);
                let span = start.merge(operand.span);
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Unary {
                        op: UnaryOp::Not,
                        operand: Box::new(operand),
                    },
                    span,
                }
            }
            TokenKind::Tilde => {
                let start = self.bump().span;
                let operand = self.parse_expr(11);
                let span = start.merge(operand.span);
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Unary {
                        op: UnaryOp::BitNot,
                        operand: Box::new(operand),
                    },
                    span,
                }
            }
            TokenKind::Star => {
                let start = self.bump().span;
                let operand = self.parse_expr(11);
                let span = start.merge(operand.span);
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Unary {
                        op: UnaryOp::Deref,
                        operand: Box::new(operand),
                    },
                    span,
                }
            }
            TokenKind::Amp => {
                let start = self.bump().span;
                let op = if *self.peek_kind() == TokenKind::KwMut {
                    self.bump();
                    UnaryOp::RefMut
                } else {
                    UnaryOp::Ref
                };
                let operand = self.parse_expr(11);
                let span = start.merge(operand.span);
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                    span,
                }
            }
            TokenKind::Pipe | TokenKind::PipePipe => {
                let start = self.current().span;
                let mut params = Vec::new();
                if *self.peek_kind() == TokenKind::PipePipe {
                    self.bump();
                } else {
                    self.bump(); // '|'
                    self.skip_newlines();
                    while !matches!(self.peek_kind(), TokenKind::Pipe | TokenKind::Eof) {
                        let Some(p_name) = self.parse_ident("closure parameter name") else {
                            break;
                        };
                        let (p_ty, p_end) = if *self.peek_kind() == TokenKind::Colon {
                            self.bump();
                            if let Some(te) = self.parse_type_expr() {
                                let sp = te.span;
                                (Some(te), sp)
                            } else {
                                (None, p_name.span)
                            }
                        } else {
                            (None, p_name.span)
                        };
                        let p_span = p_name.span.merge(p_end);
                        params.push(ClosureParam {
                            id: self.alloc_id(),
                            name: p_name,
                            ty: p_ty,
                            span: p_span,
                        });
                        self.skip_newlines();
                        if *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                            self.skip_newlines();
                        } else {
                            break;
                        }
                    }
                    let _ = self.expect(TokenKind::Pipe, "`|`");
                }
                let return_type = if *self.peek_kind() == TokenKind::Arrow {
                    self.bump();
                    self.parse_type_expr()
                } else {
                    None
                };
                let prev_allow = self.allow_struct_lit;
                self.allow_struct_lit = true;
                let body = self.parse_expr(0);
                self.allow_struct_lit = prev_allow;
                let span = start.merge(body.span);
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Closure {
                        params,
                        return_type,
                        body: Box::new(body),
                    },
                    span,
                }
            }
            TokenKind::KwTrue => {
                let span = self.bump().span;
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Bool(true)),
                    span,
                }
            }
            TokenKind::KwFalse => {
                let span = self.bump().span;
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Bool(false)),
                    span,
                }
            }
            TokenKind::IntLiteral { raw, radix, suffix } => {
                let span = self.bump().span;
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Int {
                        raw,
                        radix,
                        suffix: suffix.map(map_suffix),
                    }),
                    span,
                }
            }
            TokenKind::DecimalLiteral(raw) => {
                let span = self.bump().span;
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Decimal(raw)),
                    span,
                }
            }
            TokenKind::Float32Literal(raw) => {
                let span = self.bump().span;
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Float32(raw)),
                    span,
                }
            }
            TokenKind::Float64Literal(raw) => {
                let span = self.bump().span;
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Float64(raw)),
                    span,
                }
            }
            TokenKind::StringLiteral(s) => {
                let span = self.bump().span;
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::String(s)),
                    span,
                }
            }
            TokenKind::LParen => {
                let start = self.bump().span;
                self.skip_newlines();
                if *self.peek_kind() == TokenKind::RParen {
                    let end = self.bump().span;
                    return Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Literal(Literal::Unit),
                        span: start.merge(end),
                    };
                }
                let prev_allow = self.allow_struct_lit;
                self.allow_struct_lit = true;
                let first = self.parse_expr(0);
                self.skip_newlines();
                if *self.peek_kind() == TokenKind::Comma {
                    self.bump();
                    self.skip_newlines();
                    let mut elems = vec![first];
                    while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                        elems.push(self.parse_expr(0));
                        self.skip_newlines();
                        if *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                            self.skip_newlines();
                        } else {
                            break;
                        }
                    }
                    self.allow_struct_lit = prev_allow;
                    let end = self.expect(TokenKind::RParen, "`)`").unwrap_or(start);
                    return Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Tuple(elems),
                        span: start.merge(end),
                    };
                }
                self.allow_struct_lit = prev_allow;
                let _ = self.expect(TokenKind::RParen, "`)`");
                first
            }
            TokenKind::LBracket => {
                let start = self.bump().span;
                self.skip_newlines();
                let prev_allow = self.allow_struct_lit;
                self.allow_struct_lit = true;
                let mut elems = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
                    elems.push(self.parse_expr(0));
                    self.skip_newlines();
                    if *self.peek_kind() == TokenKind::Comma {
                        self.bump();
                        self.skip_newlines();
                    } else {
                        break;
                    }
                }
                self.allow_struct_lit = prev_allow;
                let end = self.expect(TokenKind::RBracket, "`]`").unwrap_or(start);
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::ArrayLiteral(elems),
                    span: start.merge(end),
                }
            }
            TokenKind::KwIf => self.parse_if_expr(),
            TokenKind::KwMatch => self.parse_match_expr(),
            TokenKind::KwUnsafe => {
                let start = self.bump().span;
                if let Some(b) = self.parse_block() {
                    let span = start.merge(b.span);
                    Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::UnsafeBlock(b),
                        span,
                    }
                } else {
                    Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Error,
                        span: start,
                    }
                }
            }
            TokenKind::LBrace => {
                if let Some(b) = self.parse_block() {
                    let span = b.span;
                    Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Block(b),
                        span,
                    }
                } else {
                    Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Error,
                        span: self.current().span,
                    }
                }
            }
            TokenKind::Ident(name) => {
                let first_span = self.bump().span;
                let mut span = first_span;
                let mut segments = vec![Ident {
                    name,
                    span: first_span,
                }];
                let mut type_args = Vec::new();
                while *self.peek_kind() == TokenKind::ColonColon {
                    self.bump();
                    if *self.peek_kind() == TokenKind::Lt {
                        // Turbofish `Money::<USD>::new(...)`
                        self.bump();
                        while !self.is_at_gt() && *self.peek_kind() != TokenKind::Eof {
                            match self.peek_kind().clone() {
                                TokenKind::IntLiteral { raw, radix, .. } => {
                                    let s = self.bump().span;
                                    let val = u64::from_str_radix(&raw, radix).unwrap_or(0);
                                    type_args.push(TypeArg::IntConst(val, s));
                                }
                                _ => {
                                    if let Some(t) = self.parse_type_expr() {
                                        type_args.push(TypeArg::Type(t));
                                    } else {
                                        break;
                                    }
                                }
                            }
                            if !self.is_at_gt() && *self.peek_kind() == TokenKind::Comma {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                        if let Some(gt) = self.expect_gt() {
                            span = span.merge(gt);
                        }
                    } else if let Some(seg) = self.parse_ident("path segment") {
                        span = span.merge(seg.span);
                        segments.push(seg);
                    } else {
                        break;
                    }
                }
                if segments.len() == 1
                    && self.allow_struct_lit
                    && *self.peek_kind() == TokenKind::LBrace
                {
                    let struct_name = segments.into_iter().next().unwrap();
                    let lit_type_args = type_args;
                    self.bump(); // '{'
                    self.skip_newlines();
                    let prev_allow = self.allow_struct_lit;
                    self.allow_struct_lit = true;
                    let mut fields = Vec::new();
                    while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                        let Some(f_name) = self.parse_ident("struct field name") else {
                            break;
                        };
                        let value = if *self.peek_kind() == TokenKind::Colon {
                            self.bump();
                            self.skip_newlines();
                            self.parse_expr(0)
                        } else {
                            // Shorthand `Point { x, y }` -> `Point { x: x, y: y }`
                            let sp = f_name.span;
                            Expr {
                                id: self.alloc_id(),
                                kind: ExprKind::Path {
                                    segments: vec![f_name.clone()],
                                    type_args: Vec::new(),
                                },
                                span: sp,
                            }
                        };
                        let f_span = f_name.span.merge(value.span);
                        fields.push(StructFieldInit {
                            name: f_name,
                            value,
                            span: f_span,
                        });
                        self.skip_newlines();
                        if *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                            self.skip_newlines();
                        } else {
                            break;
                        }
                    }
                    self.allow_struct_lit = prev_allow;
                    let end = self.expect(TokenKind::RBrace, "`}`").unwrap_or(span);
                    return Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::StructLiteral {
                            name: struct_name,
                            type_args: lit_type_args,
                            fields,
                        },
                        span: span.merge(end),
                    };
                }
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Path {
                        segments,
                        type_args,
                    },
                    span,
                }
            }
            other => {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0102",
                    format!("expected expression, found `{other:?}`"),
                    span,
                ));
                if !matches!(other, TokenKind::Eof | TokenKind::RBrace | TokenKind::RParen) {
                    self.bump();
                }
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Error,
                    span,
                }
            }
        }
    }

    fn parse_if_expr(&mut self) -> Expr {
        let start = self.bump().span; // 'if'
        let prev = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let cond = self.parse_expr(0);
        self.allow_struct_lit = prev;
        self.skip_newlines();
        let then_branch = self.parse_block().unwrap_or(Block {
            id: self.alloc_id(),
            stmts: Vec::new(),
            tail: None,
            span: cond.span,
        });
        let mut end = then_branch.span;
        let else_branch = if *self.peek_non_newline_kind() == TokenKind::KwElse {
            self.skip_newlines();
            self.bump(); // 'else'
            self.skip_newlines();
            let eb = if *self.peek_kind() == TokenKind::KwIf {
                self.parse_if_expr()
            } else {
                let b = self.parse_block().unwrap_or(Block {
                    id: self.alloc_id(),
                    stmts: Vec::new(),
                    tail: None,
                    span: self.current().span,
                });
                let sp = b.span;
                Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Block(b),
                    span: sp,
                }
            };
            end = eb.span;
            Some(Box::new(eb))
        } else {
            None
        };
        Expr {
            id: self.alloc_id(),
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_branch,
                else_branch,
            },
            span: start.merge(end),
        }
    }

    fn parse_match_expr(&mut self) -> Expr {
        let start = self.bump().span; // 'match'
        let prev_allow = self.allow_struct_lit;
        self.allow_struct_lit = false;
        let scrutinee = self.parse_expr(0);
        self.allow_struct_lit = prev_allow;
        self.skip_newlines();
        let _ = self.expect(TokenKind::LBrace, "`{` after `match` expression");
        self.skip_separators();

        let mut arms = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let before = self.pos;
            let pattern = self.parse_pattern();
            self.skip_newlines();
            let _ = self.expect(TokenKind::FatArrow, "`=>` in match arm");
            self.skip_newlines();
            let body = self.parse_expr(0);
            let arm_span = pattern.span.merge(body.span);
            arms.push(MatchArm {
                id: self.alloc_id(),
                pattern,
                body,
                span: arm_span,
            });
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            }
            self.skip_separators();
            if self.pos == before {
                self.bump();
            }
        }
        let end = self
            .expect(TokenKind::RBrace, "`}`")
            .unwrap_or(self.current().span);
        Expr {
            id: self.alloc_id(),
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: start.merge(end),
        }
    }

    fn parse_pattern_binding(&mut self) -> PatternBinding {
        match self.peek_kind().clone() {
            TokenKind::Underscore => {
                let span = self.bump().span;
                PatternBinding {
                    id: self.alloc_id(),
                    name: None,
                    span,
                }
            }
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                PatternBinding {
                    id: self.alloc_id(),
                    name: Some(Ident { name, span }),
                    span,
                }
            }
            other => {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!("expected pattern binding or `_`, found `{other:?}`"),
                    span,
                ));
                PatternBinding {
                    id: self.alloc_id(),
                    name: None,
                    span,
                }
            }
        }
    }

    fn parse_pattern(&mut self) -> Pattern {
        match self.peek_kind().clone() {
            TokenKind::Underscore => {
                let span = self.bump().span;
                Pattern {
                    id: self.alloc_id(),
                    kind: PatternKind::Wildcard,
                    span,
                }
            }
            TokenKind::KwTrue => {
                let span = self.bump().span;
                Pattern {
                    id: self.alloc_id(),
                    kind: PatternKind::Bool(true),
                    span,
                }
            }
            TokenKind::KwFalse => {
                let span = self.bump().span;
                Pattern {
                    id: self.alloc_id(),
                    kind: PatternKind::Bool(false),
                    span,
                }
            }
            TokenKind::Minus => {
                let start = self.bump().span;
                if let TokenKind::IntLiteral { raw, radix, .. } = self.peek_kind().clone() {
                    let end = self.bump().span;
                    let v = i64::from_str_radix(&raw, radix).unwrap_or(0).wrapping_neg();
                    Pattern {
                        id: self.alloc_id(),
                        kind: PatternKind::Int(v),
                        span: start.merge(end),
                    }
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0101",
                        "expected integer literal after `-` in pattern",
                        start,
                    ));
                    Pattern {
                        id: self.alloc_id(),
                        kind: PatternKind::Wildcard,
                        span: start,
                    }
                }
            }
            TokenKind::IntLiteral { raw, radix, .. } => {
                let span = self.bump().span;
                let v = i64::from_str_radix(&raw, radix).unwrap_or(0);
                Pattern {
                    id: self.alloc_id(),
                    kind: PatternKind::Int(v),
                    span,
                }
            }
            TokenKind::StringLiteral(s) => {
                let span = self.bump().span;
                Pattern {
                    id: self.alloc_id(),
                    kind: PatternKind::String(s),
                    span,
                }
            }
            TokenKind::Ident(name) => {
                let start = self.bump().span;
                let ident = Ident {
                    name: name.clone(),
                    span: start,
                };
                if *self.peek_kind() == TokenKind::ColonColon {
                    self.bump();
                    let second = self.parse_ident("enum or variant name").unwrap_or(Ident {
                        name: String::new(),
                        span: start,
                    });
                    let (module_alias, enum_name, variant) =
                        if *self.peek_kind() == TokenKind::ColonColon {
                            self.bump();
                            let third = self.parse_ident("enum variant name").unwrap_or(Ident {
                                name: String::new(),
                                span: second.span,
                            });
                            (Some(ident), second, third)
                        } else {
                            (None, ident, second)
                        };
                    let mut end = variant.span;
                    let mut bindings = Vec::new();
                    if *self.peek_kind() == TokenKind::LParen {
                        self.bump();
                        self.skip_newlines();
                        while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                            bindings.push(self.parse_pattern_binding());
                            self.skip_newlines();
                            if *self.peek_kind() == TokenKind::Comma {
                                self.bump();
                                self.skip_newlines();
                            } else {
                                break;
                            }
                        }
                        if let Some(rp) = self.expect(TokenKind::RParen, "`)`") {
                            end = rp;
                        }
                    }
                    return Pattern {
                        id: self.alloc_id(),
                        kind: PatternKind::Variant {
                            module_alias,
                            enum_name,
                            variant,
                            bindings,
                        },
                        span: start.merge(end),
                    };
                }
                if name == "None" {
                    return Pattern {
                        id: self.alloc_id(),
                        kind: PatternKind::None,
                        span: start,
                    };
                }
                if matches!(name.as_str(), "Some" | "Ok" | "Err")
                    && *self.peek_kind() == TokenKind::LParen
                {
                    self.bump();
                    self.skip_newlines();
                    let bind = self.parse_pattern_binding();
                    self.skip_newlines();
                    let end = self.expect(TokenKind::RParen, "`)`").unwrap_or(bind.span);
                    let kind = match name.as_str() {
                        "Some" => PatternKind::Some(bind),
                        "Ok" => PatternKind::Ok(bind),
                        _ => PatternKind::Err(bind),
                    };
                    return Pattern {
                        id: self.alloc_id(),
                        kind,
                        span: start.merge(end),
                    };
                }
                Pattern {
                    id: self.alloc_id(),
                    kind: PatternKind::Binding(PatternBinding {
                        id: self.alloc_id(),
                        name: Some(ident),
                        span: start,
                    }),
                    span: start,
                }
            }
            other => {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!("expected match pattern, found `{other:?}`"),
                    span,
                ));
                if !matches!(other, TokenKind::Eof | TokenKind::RBrace | TokenKind::FatArrow) {
                    self.bump();
                }
                Pattern {
                    id: self.alloc_id(),
                    kind: PatternKind::Wildcard,
                    span,
                }
            }
        }
    }
}

fn expr_to_assign_target(expr: Expr) -> Option<AssignTarget> {
    if let ExprKind::Index { receiver, index } = expr.kind {
        if let ExprKind::Path {
            segments,
            type_args,
        } = receiver.kind
            && segments.len() == 1
            && type_args.is_empty()
        {
            return Some(AssignTarget::Index {
                root: segments.into_iter().next().unwrap(),
                index,
            });
        }
        return None;
    }
    let mut rev_steps = Vec::new();
    let mut cur = expr;
    loop {
        match cur.kind {
            ExprKind::Path {
                segments,
                type_args,
            } if segments.len() == 1 && type_args.is_empty() => {
                let root = segments.into_iter().next().unwrap();
                if rev_steps.is_empty() {
                    return Some(AssignTarget::Var(root));
                }
                rev_steps.reverse();
                return Some(AssignTarget::Field {
                    root,
                    steps: rev_steps,
                });
            }
            ExprKind::Field { receiver, field } => {
                rev_steps.push(FieldStep::Named(field));
                cur = *receiver;
            }
            ExprKind::TupleIndex {
                receiver,
                index,
                index_span,
            } => {
                rev_steps.push(FieldStep::Index(index, index_span));
                cur = *receiver;
            }
            _ => return None,
        }
    }
}

fn infix_op(kind: &TokenKind) -> Option<(BinaryOp, u8)> {
    match kind {
        TokenKind::PipePipe => Some((BinaryOp::Or, 1)),
        TokenKind::AmpAmp => Some((BinaryOp::And, 2)),
        TokenKind::EqEq => Some((BinaryOp::Eq, 3)),
        TokenKind::BangEq => Some((BinaryOp::Ne, 3)),
        TokenKind::Lt => Some((BinaryOp::Lt, 4)),
        TokenKind::LtEq => Some((BinaryOp::Le, 4)),
        TokenKind::Gt => Some((BinaryOp::Gt, 4)),
        TokenKind::GtEq => Some((BinaryOp::Ge, 4)),
        TokenKind::Pipe => Some((BinaryOp::BitOr, 5)),
        TokenKind::Caret => Some((BinaryOp::BitXor, 6)),
        TokenKind::Amp => Some((BinaryOp::BitAnd, 7)),
        TokenKind::Shl => Some((BinaryOp::Shl, 8)),
        TokenKind::Shr => Some((BinaryOp::Shr, 8)),
        TokenKind::Plus => Some((BinaryOp::Add, 9)),
        TokenKind::Minus => Some((BinaryOp::Sub, 9)),
        TokenKind::Star => Some((BinaryOp::Mul, 10)),
        TokenKind::Slash => Some((BinaryOp::Div, 10)),
        TokenKind::Percent => Some((BinaryOp::Rem, 10)),
        _ => None,
    }
}

fn map_suffix(s: IntSuffix) -> IntLitSuffix {
    match s {
        IntSuffix::I8 => IntLitSuffix::I8,
        IntSuffix::I16 => IntLitSuffix::I16,
        IntSuffix::I32 => IntLitSuffix::I32,
        IntSuffix::I64 => IntLitSuffix::I64,
        IntSuffix::U8 => IntLitSuffix::U8,
        IntSuffix::U16 => IntLitSuffix::U16,
        IntSuffix::U32 => IntLitSuffix::U32,
        IntSuffix::U64 => IntLitSuffix::U64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_lexer::lex;
    use velo_span::FileId;

    #[test]
    fn parses_hello_velo_with_effects_and_decimal_example() {
        let src = r#"
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let message = "Hello from VELO"
    print(message)
    let a = 0.1
    let b = 0.2
    let c = a + b
    assert(c == 0.3)
    return Ok(())
}
"#;
        let mut diags = DiagnosticBag::default();
        let tokens = lex(FileId(0), src, &mut diags);
        let prog = parse(&tokens, &mut diags);
        assert!(!diags.has_errors(), "unexpected errors: {:?}", diags.items());
        assert_eq!(prog.items.len(), 1);
        match &prog.items[0] {
            Item::Function(f) => {
                assert_eq!(f.name.name, "main");
                assert_eq!(f.effects.len(), 1);
                assert_eq!(f.effects[0].display_path(), "io.stdout");
                assert_eq!(f.body.stmts.len(), 7);
            }
            _ => panic!("expected function"),
        }
    }

    #[test]
    fn recovers_from_multiple_syntax_errors() {
        let src = r#"
fn broken() -> Unit {
    let a =
    let b = 0.2
    assert( )
}
"#;
        let mut diags = DiagnosticBag::default();
        let tokens = lex(FileId(0), src, &mut diags);
        let _ = parse(&tokens, &mut diags);
        assert!(diags.error_count() >= 2);
    }
}
