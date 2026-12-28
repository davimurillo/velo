//! Recursive-descent and Pratt parser with error recovery for VELO (VELO-SPEC-002).

use velo_ast::*;
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_lexer::{IntSuffix, Token, TokenKind};
use velo_span::Span;

/// Parses a lexed token stream into a VELO [`Program`], accumulating syntax diagnostics.
pub fn parse(tokens: &[Token], diags: &mut DiagnosticBag) -> Program {
    let mut parser = Parser {
        tokens,
        pos: 0,
        next_id: 1,
        diags,
    };
    parser.parse_program()
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    next_id: u32,
    diags: &'a mut DiagnosticBag,
}

impl<'a> Parser<'a> {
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
                | TokenKind::KwFn
                | TokenKind::KwStruct
                | TokenKind::KwEnum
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
        let is_pub = if *self.peek_kind() == TokenKind::KwPub {
            self.bump();
            true
        } else {
            false
        };
        match self.peek_kind() {
            TokenKind::KwFn => self.parse_function(is_pub).map(Item::Function),
            TokenKind::KwStruct => self.parse_struct(is_pub).map(Item::Struct),
            TokenKind::KwEnum => self.parse_enum(is_pub).map(Item::Enum),
            TokenKind::KwConst => self.parse_const(is_pub).map(Item::Const),
            TokenKind::KwType => self.parse_type_alias(is_pub).map(Item::TypeAlias),
            other => {
                let span = self.current().span;
                self.diags.push(Diagnostic::error(
                    "E0101",
                    format!("expected top-level item (`fn`, `struct`, `enum`, `const`, `type`), found `{other:?}`"),
                    span,
                ));
                self.bump();
                None
            }
        }
    }

    fn parse_type_params(&mut self) -> Vec<Ident> {
        let mut params = Vec::new();
        if *self.peek_kind() != TokenKind::Lt {
            return params;
        }
        self.bump(); // '<'
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Gt | TokenKind::Eof) {
            if let Some(id) = self.parse_ident("type parameter") {
                params.push(id);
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
        let _ = self.expect(TokenKind::Gt, "`>`");
        params
    }

    fn parse_function(&mut self, is_pub: bool) -> Option<FunctionDecl> {
        let start = self.bump().span; // 'fn'
        let name = self.parse_ident("function name")?;
        let type_params = self.parse_type_params();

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
        self.expect(TokenKind::RParen, "`)`")?;

        let return_type = if *self.peek_kind() == TokenKind::Arrow {
            self.bump();
            Some(self.parse_type_expr()?)
        } else {
            None
        };

        let mut effects = Vec::new();
        if *self.peek_kind() == TokenKind::KwEffects {
            self.bump();
            self.expect(TokenKind::LBracket, "`[` after `effects`")?;
            self.skip_newlines();
            while !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
                let first = self.parse_ident("effect name")?;
                let mut segs = vec![first.name];
                let mut eff_span = first.span;
                while *self.peek_kind() == TokenKind::Dot {
                    self.bump();
                    let next = self.parse_ident("effect segment")?;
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
            self.expect(TokenKind::RBracket, "`]`")?;
        }

        self.skip_newlines();
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(FunctionDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            type_params,
            params,
            return_type,
            effects,
            body,
            span,
        })
    }

    fn parse_struct(&mut self, is_pub: bool) -> Option<StructDecl> {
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
                    while !matches!(self.peek_kind(), TokenKind::Gt | TokenKind::Eof) {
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
                        if *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    if let Some(gt_span) = self.expect(TokenKind::Gt, "`>`") {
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
                        match expr.kind {
                            ExprKind::Path { segments, type_args }
                                if segments.len() == 1 && type_args.is_empty() =>
                            {
                                stmts.push(Stmt {
                                    id: self.alloc_id(),
                                    kind: StmtKind::Assign {
                                        target: segments.into_iter().next().unwrap(),
                                        value: rhs,
                                    },
                                    span,
                                });
                            }
                            _ => {
                                self.diags.push(Diagnostic::error(
                                    "E0101",
                                    "invalid assignment target; expected identifier",
                                    expr.span,
                                ));
                            }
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
        let cond = self.parse_expr(0);
        self.skip_newlines();
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(Stmt {
            id: self.alloc_id(),
            kind: StmtKind::While { cond, body },
            span,
        })
    }

    fn parse_expr(&mut self, min_prec: u8) -> Expr {
        let mut lhs = self.parse_prefix();

        loop {
            // Postfix operators: call, method/field, `?`, `as`
            match self.peek_kind() {
                TokenKind::LParen => {
                    self.bump();
                    self.skip_newlines();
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
                let operand = self.parse_expr(7);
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
                let operand = self.parse_expr(7);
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
            TokenKind::Amp => {
                let start = self.bump().span;
                let op = if *self.peek_kind() == TokenKind::KwMut {
                    self.bump();
                    UnaryOp::RefMut
                } else {
                    UnaryOp::Ref
                };
                let operand = self.parse_expr(7);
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
                let inner = self.parse_expr(0);
                self.skip_newlines();
                let _ = self.expect(TokenKind::RParen, "`)`");
                inner
            }
            TokenKind::KwIf => self.parse_if_expr(),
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
                        while !matches!(self.peek_kind(), TokenKind::Gt | TokenKind::Eof) {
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
                            if *self.peek_kind() == TokenKind::Comma {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                        if let Some(gt) = self.expect(TokenKind::Gt, "`>`") {
                            span = span.merge(gt);
                        }
                    } else if let Some(seg) = self.parse_ident("path segment") {
                        span = span.merge(seg.span);
                        segments.push(seg);
                    } else {
                        break;
                    }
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
        let cond = self.parse_expr(0);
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
        TokenKind::Plus => Some((BinaryOp::Add, 5)),
        TokenKind::Minus => Some((BinaryOp::Sub, 5)),
        TokenKind::Star => Some((BinaryOp::Mul, 6)),
        TokenKind::Slash => Some((BinaryOp::Div, 6)),
        TokenKind::Percent => Some((BinaryOp::Rem, 6)),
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
