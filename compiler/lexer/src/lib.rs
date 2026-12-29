//! Deterministic lexical analyzer for VELO (VELO-SPEC-001).
//!
//! Decimal literals are preserved verbatim in base-10 text and never passed through `f32`/`f64`.

use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_span::{FileId, Span};

/// Integer type suffix explicitly attached to an integer literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntSuffix {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

/// Token classification per VELO-SPEC-001.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    // Keywords
    KwFn,
    KwLet,
    KwMut,
    KwReturn,
    KwIf,
    KwElse,
    KwWhile,
    KwFor,
    KwIn,
    KwLoop,
    KwBreak,
    KwContinue,
    KwMatch,
    KwStruct,
    KwEnum,
    KwTrait,
    KwImpl,
    KwType,
    KwPub,
    KwMod,
    KwImport,
    KwAs,
    KwTrue,
    KwFalse,
    KwEffects,
    KwDiscard,
    KwAssert,
    KwConst,
    KwExtern,
    KwUnsafe,
    KwProfile,

    // Identifiers & Literals
    Ident(String),
    Underscore,
    IntLiteral {
        raw: String,
        radix: u32,
        suffix: Option<IntSuffix>,
    },
    /// Exact base-10 decimal literal (default for literals with `.` or `e`/`E`).
    DecimalLiteral(String),
    /// Explicit IEEE-754 float literals requiring `f32` or `f64` suffix.
    Float32Literal(String),
    Float64Literal(String),
    StringLiteral(String),

    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    BangEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    AmpAmp,
    PipePipe,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    Bang,
    Eq,
    Arrow,
    FatArrow,
    Amp,
    Question,

    // Separators & Delimiters
    Colon,
    ColonColon,
    Comma,
    Dot,
    DotDot,
    Semicolon,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Hash,

    // Structural
    Newline,
    Eof,
}

/// A single lexed token with its exact UTF-8 byte span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Tokenizes `source` for `file_id`, pushing any lexical errors to `diags`.
pub fn lex(file_id: FileId, source: &str, diags: &mut DiagnosticBag) -> Vec<Token> {
    let mut lexer = Lexer {
        file_id,
        bytes: source.as_bytes(),
        source,
        pos: 0,
        diags,
    };
    lexer.tokenize()
}

struct Lexer<'a> {
    file_id: FileId,
    bytes: &'a [u8],
    source: &'a str,
    pos: usize,
    diags: &'a mut DiagnosticBag,
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn span(&self, start: usize, end: usize) -> Span {
        Span::new(self.file_id, start as u32, end as u32)
    }

    fn tokenize(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        while let Some(b) = self.peek() {
            match b {
                b' ' | b'\t' | b'\r' => {
                    self.pos += 1;
                }
                b'\n' => {
                    let start = self.pos;
                    self.pos += 1;
                    tokens.push(Token {
                        kind: TokenKind::Newline,
                        span: self.span(start, self.pos),
                    });
                }
                b'/' if self.peek_at(1) == Some(b'/') => {
                    self.pos += 2;
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                b'/' if self.peek_at(1) == Some(b'*') => {
                    self.skip_block_comment();
                }
                b'"' => {
                    if let Some(tok) = self.lex_string() {
                        tokens.push(tok);
                    }
                }
                b'0'..=b'9' => {
                    tokens.push(self.lex_number());
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    tokens.push(self.lex_ident_or_keyword());
                }
                _ => {
                    if let Some(tok) = self.lex_punctuation() {
                        tokens.push(tok);
                    }
                }
            }
        }
        tokens.push(Token {
            kind: TokenKind::Eof,
            span: self.span(self.pos, self.pos),
        });
        tokens
    }

    fn skip_block_comment(&mut self) {
        let start = self.pos;
        self.pos += 2;
        let mut depth = 1usize;
        while depth > 0 {
            match (self.peek(), self.peek_at(1)) {
                (Some(b'/'), Some(b'*')) => {
                    self.pos += 2;
                    depth += 1;
                }
                (Some(b'*'), Some(b'/')) => {
                    self.pos += 2;
                    depth -= 1;
                }
                (Some(_), _) => {
                    self.pos += 1;
                }
                (None, _) => {
                    self.diags.push(Diagnostic::error(
                        "E0002",
                        "unterminated block comment",
                        self.span(start, self.pos),
                    ));
                    return;
                }
            }
        }
    }

    fn lex_string(&mut self) -> Option<Token> {
        let start = self.pos;
        self.pos += 1; // opening '"'
        let mut value = String::new();
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    self.pos += 1;
                    return Some(Token {
                        kind: TokenKind::StringLiteral(value),
                        span: self.span(start, self.pos),
                    });
                }
                b'\n' => {
                    self.diags.push(Diagnostic::error(
                        "E0001",
                        "unterminated string literal",
                        self.span(start, self.pos),
                    ));
                    return None;
                }
                b'\\' => {
                    let esc_start = self.pos;
                    self.pos += 1;
                    match self.bump() {
                        Some(b'n') => value.push('\n'),
                        Some(b'r') => value.push('\r'),
                        Some(b't') => value.push('\t'),
                        Some(b'\\') => value.push('\\'),
                        Some(b'"') => value.push('"'),
                        Some(b'0') => value.push('\0'),
                        Some(other) => {
                            self.diags.push(Diagnostic::error(
                                "E0003",
                                format!("invalid escape sequence `\\{}`", other as char),
                                self.span(esc_start, self.pos),
                            ));
                        }
                        None => {
                            self.diags.push(Diagnostic::error(
                                "E0001",
                                "unterminated string literal",
                                self.span(start, self.pos),
                            ));
                            return None;
                        }
                    }
                }
                _ => {
                    let ch = self.source[self.pos..].chars().next().unwrap();
                    value.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        self.diags.push(Diagnostic::error(
            "E0001",
            "unterminated string literal",
            self.span(start, self.pos),
        ));
        None
    }

    fn lex_number(&mut self) -> Token {
        let start = self.pos;

        // Check hex / binary / octal prefix
        if self.peek() == Some(b'0')
            && let Some(prefix @ (b'x' | b'X' | b'b' | b'B' | b'o' | b'O')) = self.peek_at(1)
        {
            self.pos += 2;
            let radix = match prefix {
                b'x' | b'X' => 16,
                b'b' | b'B' => 2,
                _ => 8,
            };
            let mut digits = String::new();
            while let Some(c) = self.peek() {
                if c == b'_' {
                    self.pos += 1;
                    continue;
                }
                if (c as char).is_digit(radix) {
                    digits.push(c as char);
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let suffix = self.lex_number_suffix(start, false);
            if digits.is_empty() {
                self.diags.push(Diagnostic::error(
                    "E0005",
                    "missing digits in base-prefixed integer literal",
                    self.span(start, self.pos),
                ));
            }
            return Token {
                kind: TokenKind::IntLiteral {
                    raw: digits,
                    radix,
                    suffix: suffix.into_int_suffix(),
                },
                span: self.span(start, self.pos),
            };
        }

        let mut clean = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                clean.push(c as char);
                self.pos += 1;
            } else if c == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }

        let mut is_decimal = false;

        // Fractional part: only consume '.' if followed by an ASCII digit
        // so `1.div_round(...)` remains integer `1`, `.`, `div_round`!
        if self.peek() == Some(b'.') && self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) {
            is_decimal = true;
            clean.push('.');
            self.pos += 1;
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    clean.push(c as char);
                    self.pos += 1;
                } else if c == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }

        // Optional exponent part `[eE][+-]?[0-9]+`
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_decimal = true;
            clean.push('e');
            self.pos += 1;
            if let Some(sign @ (b'+' | b'-')) = self.peek() {
                clean.push(sign as char);
                self.pos += 1;
            }
            let mut exp_digits = 0usize;
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    clean.push(c as char);
                    exp_digits += 1;
                    self.pos += 1;
                } else if c == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if exp_digits == 0 {
                self.diags.push(Diagnostic::error(
                    "E0005",
                    "missing digits in exponent of numeric literal",
                    self.span(start, self.pos),
                ));
            }
        }

        let suffix = self.lex_number_suffix(start, is_decimal);
        let span = self.span(start, self.pos);
        let kind = match suffix {
            NumSuffix::None if is_decimal => TokenKind::DecimalLiteral(clean),
            NumSuffix::None => TokenKind::IntLiteral {
                raw: clean,
                radix: 10,
                suffix: None,
            },
            NumSuffix::Float32 => TokenKind::Float32Literal(clean),
            NumSuffix::Float64 => TokenKind::Float64Literal(clean),
            NumSuffix::Int(s) => {
                if is_decimal {
                    self.diags.push(Diagnostic::error(
                        "E0005",
                        "integer type suffix cannot be applied to a decimal literal",
                        span,
                    ));
                    TokenKind::DecimalLiteral(clean)
                } else {
                    TokenKind::IntLiteral {
                        raw: clean,
                        radix: 10,
                        suffix: Some(s),
                    }
                }
            }
            NumSuffix::Invalid => {
                if is_decimal {
                    TokenKind::DecimalLiteral(clean)
                } else {
                    TokenKind::IntLiteral {
                        raw: clean,
                        radix: 10,
                        suffix: None,
                    }
                }
            }
        };

        Token { kind, span }
    }

    fn lex_number_suffix(&mut self, lit_start: usize, _is_decimal: bool) -> NumSuffix {
        if !self
            .peek()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        {
            return NumSuffix::None;
        }
        let suf_start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            self.pos += 1;
        }
        let suf = &self.source[suf_start..self.pos];
        match suf {
            "i8" => NumSuffix::Int(IntSuffix::I8),
            "i16" => NumSuffix::Int(IntSuffix::I16),
            "i32" => NumSuffix::Int(IntSuffix::I32),
            "i64" => NumSuffix::Int(IntSuffix::I64),
            "u8" => NumSuffix::Int(IntSuffix::U8),
            "u16" => NumSuffix::Int(IntSuffix::U16),
            "u32" => NumSuffix::Int(IntSuffix::U32),
            "u64" => NumSuffix::Int(IntSuffix::U64),
            "f32" => NumSuffix::Float32,
            "f64" => NumSuffix::Float64,
            _ => {
                self.diags.push(Diagnostic::error(
                    "E0005",
                    format!("unknown numeric literal suffix `{suf}`"),
                    self.span(lit_start, self.pos),
                ));
                NumSuffix::Invalid
            }
        }
    }

    fn lex_ident_or_keyword(&mut self) -> Token {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            self.pos += 1;
        }
        let text = &self.source[start..self.pos];
        let kind = match text {
            "fn" => TokenKind::KwFn,
            "let" => TokenKind::KwLet,
            "mut" => TokenKind::KwMut,
            "return" => TokenKind::KwReturn,
            "if" => TokenKind::KwIf,
            "else" => TokenKind::KwElse,
            "while" => TokenKind::KwWhile,
            "for" => TokenKind::KwFor,
            "in" => TokenKind::KwIn,
            "loop" => TokenKind::KwLoop,
            "break" => TokenKind::KwBreak,
            "continue" => TokenKind::KwContinue,
            "match" => TokenKind::KwMatch,
            "struct" => TokenKind::KwStruct,
            "enum" => TokenKind::KwEnum,
            "trait" => TokenKind::KwTrait,
            "impl" => TokenKind::KwImpl,
            "type" => TokenKind::KwType,
            "pub" => TokenKind::KwPub,
            "mod" => TokenKind::KwMod,
            "import" => TokenKind::KwImport,
            "as" => TokenKind::KwAs,
            "true" => TokenKind::KwTrue,
            "false" => TokenKind::KwFalse,
            "effects" => TokenKind::KwEffects,
            "discard" => TokenKind::KwDiscard,
            "assert" => TokenKind::KwAssert,
            "const" => TokenKind::KwConst,
            "extern" => TokenKind::KwExtern,
            "unsafe" => TokenKind::KwUnsafe,
            "profile" => TokenKind::KwProfile,
            "_" => TokenKind::Underscore,
            _ => TokenKind::Ident(text.to_string()),
        };
        Token {
            kind,
            span: self.span(start, self.pos),
        }
    }

    fn lex_punctuation(&mut self) -> Option<Token> {
        let start = self.pos;
        let b = self.bump()?;
        let kind = match b {
            b'+' => TokenKind::Plus,
            b'*' => TokenKind::Star,
            b'/' => TokenKind::Slash,
            b'%' => TokenKind::Percent,
            b',' => TokenKind::Comma,
            b'.' => {
                if self.peek() == Some(b'.') {
                    self.pos += 1;
                    TokenKind::DotDot
                } else {
                    TokenKind::Dot
                }
            }
            b';' => TokenKind::Semicolon,
            b'?' => TokenKind::Question,
            b'#' => TokenKind::Hash,
            b'(' => TokenKind::LParen,
            b')' => TokenKind::RParen,
            b'{' => TokenKind::LBrace,
            b'}' => TokenKind::RBrace,
            b'[' => TokenKind::LBracket,
            b']' => TokenKind::RBracket,
            b'-' => {
                if self.peek() == Some(b'>') {
                    self.pos += 1;
                    TokenKind::Arrow
                } else {
                    TokenKind::Minus
                }
            }
            b'=' => match self.peek() {
                Some(b'=') => {
                    self.pos += 1;
                    TokenKind::EqEq
                }
                Some(b'>') => {
                    self.pos += 1;
                    TokenKind::FatArrow
                }
                _ => TokenKind::Eq,
            },
            b'!' => {
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    TokenKind::BangEq
                } else {
                    TokenKind::Bang
                }
            }
            b'^' => TokenKind::Caret,
            b'~' => TokenKind::Tilde,
            b'<' => match self.peek() {
                Some(b'=') => {
                    self.pos += 1;
                    TokenKind::LtEq
                }
                Some(b'<') => {
                    self.pos += 1;
                    TokenKind::Shl
                }
                _ => TokenKind::Lt,
            },
            b'>' => match self.peek() {
                Some(b'=') => {
                    self.pos += 1;
                    TokenKind::GtEq
                }
                Some(b'>') => {
                    self.pos += 1;
                    TokenKind::Shr
                }
                _ => TokenKind::Gt,
            },
            b'&' => {
                if self.peek() == Some(b'&') {
                    self.pos += 1;
                    TokenKind::AmpAmp
                } else {
                    TokenKind::Amp
                }
            }
            b'|' => {
                if self.peek() == Some(b'|') {
                    self.pos += 1;
                    TokenKind::PipePipe
                } else {
                    TokenKind::Pipe
                }
            }
            b':' => {
                if self.peek() == Some(b':') {
                    self.pos += 1;
                    TokenKind::ColonColon
                } else {
                    TokenKind::Colon
                }
            }
            _ => {
                let ch = self.source[start..].chars().next().unwrap();
                self.pos = start + ch.len_utf8();
                self.diags.push(Diagnostic::error(
                    "E0004",
                    format!("unexpected character `{ch}`"),
                    self.span(start, self.pos),
                ));
                return None;
            }
        };
        Some(Token {
            kind,
            span: self.span(start, self.pos),
        })
    }
}

enum NumSuffix {
    None,
    Int(IntSuffix),
    Float32,
    Float64,
    Invalid,
}

impl NumSuffix {
    fn into_int_suffix(self) -> Option<IntSuffix> {
        match self {
            Self::Int(s) => Some(s),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_exact_decimal_digits_and_explicit_floats() {
        let mut diags = DiagnosticBag::default();
        let src = "let a = 0.1\nlet b = 123_456.78901234567890\nlet f = 0.1f64\n";
        let tokens = lex(FileId(0), src, &mut diags);
        assert!(!diags.has_errors());

        let decs: Vec<&str> = tokens
            .iter()
            .filter_map(|t| match &t.kind {
                TokenKind::DecimalLiteral(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(decs, vec!["0.1", "123456.78901234567890"]);

        let floats: Vec<&str> = tokens
            .iter()
            .filter_map(|t| match &t.kind {
                TokenKind::Float64Literal(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(floats, vec!["0.1"]);
    }

    #[test]
    fn reports_unterminated_string_and_comment_without_panicking() {
        let mut diags = DiagnosticBag::default();
        let _ = lex(FileId(0), "let s = \"abc\n/* unclosed", &mut diags);
        assert_eq!(diags.error_count(), 2);
        assert_eq!(diags.items()[0].code, "E0001");
        assert_eq!(diags.items()[1].code, "E0002");
    }
}
