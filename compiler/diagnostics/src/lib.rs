//! Structured compiler diagnostics (VELO-SPEC-006).

use std::fmt::Write as _;
use velo_span::{SourceMap, Span};

/// Diagnostic severity level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

impl Severity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Note => "note",
        }
    }
}

/// Secondary span label providing extra context on a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub message: String,
}

/// A single structured compiler diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub primary_span: Span,
    pub labels: Vec<Label>,
    pub help: Option<String>,
}

impl Diagnostic {
    pub fn error(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            primary_span: span,
            labels: Vec::new(),
            help: None,
        }
    }

    pub fn warning(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            message: message.into(),
            primary_span: span,
            labels: Vec::new(),
            help: None,
        }
    }

    pub fn with_label(mut self, span: Span, message: impl Into<String>) -> Self {
        self.labels.push(Label {
            span,
            message: message.into(),
        });
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }
}

/// Policy flags controlling warning elevation (VELO-SPEC-006).
#[derive(Debug, Clone, Copy, Default)]
pub struct DiagnosticPolicy {
    pub deny_unused_result: bool,
    pub deny_warnings: bool,
}

/// Accumulator for all diagnostics emitted across compiler phases.
#[derive(Debug, Default, Clone)]
pub struct DiagnosticBag {
    items: Vec<Diagnostic>,
    policy: DiagnosticPolicy,
}

impl DiagnosticBag {
    pub fn new(policy: DiagnosticPolicy) -> Self {
        Self {
            items: Vec::new(),
            policy,
        }
    }

    pub fn push(&mut self, mut diag: Diagnostic) {
        if diag.severity == Severity::Warning
            && (self.policy.deny_warnings
                || (self.policy.deny_unused_result && diag.code == "W0101"))
        {
            diag.severity = Severity::Error;
        }
        self.items.push(diag);
    }

    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.items
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.items
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    /// Renders all diagnostics in human-readable form with source snippets.
    pub fn render_text(&self, source_map: &SourceMap) -> String {
        let mut out = String::new();
        for diag in &self.items {
            let _ = writeln!(out, "{}[{}]: {}", diag.severity.as_str(), diag.code, diag.message);
            if let Some(file) = source_map.get(diag.primary_span.file) {
                let lc = file.line_col(diag.primary_span.start);
                let _ = writeln!(out, "  --> {}:{}", file.name, lc);
                if let Some(line_str) = file.line_text(lc.line) {
                    let gutter = format!("{}", lc.line);
                    let pad = " ".repeat(gutter.len());
                    let _ = writeln!(out, " {pad} |");
                    let _ = writeln!(out, " {gutter} | {line_str}");
                    let col_offset = (lc.col.saturating_sub(1)) as usize;
                    let width = (diag.primary_span.end.saturating_sub(diag.primary_span.start)
                        as usize)
                        .max(1);
                    let carets = "^".repeat(width.min(line_str.len().saturating_sub(col_offset).max(1)));
                    let _ = writeln!(
                        out,
                        " {pad} | {}{}",
                        " ".repeat(col_offset),
                        carets
                    );
                }
            }
            for label in &diag.labels {
                if let Some(file) = source_map.get(label.span.file) {
                    let lc = file.line_col(label.span.start);
                    let _ = writeln!(out, "  note ({}:{}): {}", file.name, lc, label.message);
                }
            }
            if let Some(help) = &diag.help {
                let _ = writeln!(out, "  help: {help}");
            }
        }
        out
    }

    /// Renders all diagnostics as deterministic structured JSON (zero external deps).
    pub fn render_json(&self, source_map: &SourceMap) -> String {
        let mut out = String::from("[");
        for (i, diag) in self.items.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let (file_name, line, col) = source_map
                .get(diag.primary_span.file)
                .map(|f| {
                    let lc = f.line_col(diag.primary_span.start);
                    (f.name.as_str(), lc.line, lc.col)
                })
                .unwrap_or(("<unknown>", 0, 0));
            let _ = write!(
                out,
                "{{\"severity\":\"{}\",\"code\":\"{}\",\"message\":\"{}\",\"file\":\"{}\",\"line\":{},\"col\":{},\"start\":{},\"end\":{}",
                diag.severity.as_str(),
                diag.code,
                escape_json(&diag.message),
                escape_json(file_name),
                line,
                col,
                diag.primary_span.start,
                diag.primary_span.end
            );
            if let Some(help) = &diag.help {
                let _ = write!(out, ",\"help\":\"{}\"", escape_json(help));
            }
            out.push('}');
        }
        out.push(']');
        out
    }
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deny_unused_result_elevates_w0101_to_error() {
        let mut bag = DiagnosticBag::new(DiagnosticPolicy {
            deny_unused_result: true,
            deny_warnings: false,
        });
        bag.push(Diagnostic::warning("W0101", "unused Result", Span::DUMMY));
        assert!(bag.has_errors());
        assert_eq!(bag.error_count(), 1);
        assert_eq!(bag.warning_count(), 0);
    }

    #[test]
    fn renders_text_and_json_formats() {
        let mut sm = SourceMap::new();
        let f = sm.add_file("sample.velo", "let x = 1\nx = 2\n");
        let mut bag = DiagnosticBag::default();
        bag.push(
            Diagnostic::error("E0401", "cannot assign to immutable variable `x`", Span::new(f, 10, 11))
                .with_help("declare with `let mut x`"),
        );
        let text = bag.render_text(&sm);
        assert!(text.contains("error[E0401]"));
        assert!(text.contains("sample.velo:2:1"));
        assert!(text.contains("let mut x"));

        let json = bag.render_json(&sm);
        assert!(json.contains("\"code\":\"E0401\""));
        assert!(json.contains("\"line\":2"));
    }
}
