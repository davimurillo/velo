//! Canonical, idempotent source code formatter for VELO (VELO-SPEC-009).
//!
//! Guarantees:
//! - Idempotence: `format_source(&format_source(src)) == format_source(src)`
//! - Exact preservation of comments, string literals, and decimal literal scales (`0.100`).
//! - Canonical 4-space indentation and consistent operator spacing.

/// Formats a VELO source file according to VELO-SPEC-009 canonical rules.
pub fn format_source(source: &str) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    let mut indent: usize = 0;
    let mut prev_blank = true; // suppresses leading blank lines
    let mut in_block_comment_depth: usize = 0;

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !prev_blank {
                out_lines.push(String::new());
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;

        // Preserve block comments verbatim with current indentation
        if in_block_comment_depth > 0 || trimmed.starts_with("/*") {
            let (opens, closes) = count_block_comment_delims(trimmed);
            let pad = "    ".repeat(indent);
            out_lines.push(format!("{pad}{trimmed}"));
            in_block_comment_depth = in_block_comment_depth
                .saturating_add(opens)
                .saturating_sub(closes);
            continue;
        }

        // Preserve full-line comments with current indentation
        if trimmed.starts_with("//") {
            let pad = "    ".repeat(indent);
            out_lines.push(format!("{pad}{trimmed}"));
            continue;
        }

        let (code_part, trailing_comment) = split_trailing_comment(trimmed);
        let code_trimmed = code_part.trim();

        // Dedent before emitting lines that begin with `}`
        let leading_closes = code_trimmed.chars().take_while(|&c| c == '}').count();
        indent = indent.saturating_sub(leading_closes);

        let formatted_code = format_code_line(code_trimmed);
        let pad = "    ".repeat(indent);
        let mut line = format!("{pad}{formatted_code}");
        if let Some(comment) = trailing_comment {
            if !formatted_code.is_empty() {
                line.push(' ');
            }
            line.push_str(comment.trim());
        }
        out_lines.push(line);

        // Adjust indent for net brace delta after leading closes
        let (opens, closes) = count_code_braces(code_trimmed);
        let remaining_closes = closes.saturating_sub(leading_closes);
        indent = indent.saturating_add(opens).saturating_sub(remaining_closes);
    }

    // Trim trailing blank lines and guarantee single trailing newline
    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }
    if out_lines.is_empty() {
        String::new()
    } else {
        let mut res = out_lines.join("\n");
        res.push('\n');
        res
    }
}

fn count_block_comment_delims(line: &str) -> (usize, usize) {
    let bytes = line.as_bytes();
    let mut opens = 0;
    let mut closes = 0;
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
            opens += 1;
            i += 2;
        } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            closes += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    (opens, closes)
}

fn split_trailing_comment(line: &str) -> (&str, Option<&str>) {
    let bytes = line.as_bytes();
    let mut in_str = false;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' && in_str {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = !in_str;
            i += 1;
            continue;
        }
        if !in_str && b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return (&line[..i], Some(&line[i..]));
        }
        i += 1;
    }
    (line, None)
}

fn count_code_braces(code: &str) -> (usize, usize) {
    let mut in_str = false;
    let mut escaped = false;
    let mut opens = 0;
    let mut closes = 0;
    for ch in code.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_str {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_str = !in_str;
            continue;
        }
        if !in_str {
            if ch == '{' {
                opens += 1;
            } else if ch == '}' {
                closes += 1;
            }
        }
    }
    (opens, closes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FmtTok {
    Word(String),
    Number(String),
    Str(String),
    Op(String),
}

fn format_code_line(code: &str) -> String {
    let tokens = tokenize_line(code);
    if tokens.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(code.len() + 8);
    let mut angle_depth: usize = 0;
    let mut prev_closed_generic = false;
    let mut prev_was_unary_star = false;
    let mut prev_was_unary_amp = false;
    let mut in_closure_params = false;
    let mut prev_opened_closure = false;

    for (i, tok) in tokens.iter().enumerate() {
        let prev = if i > 0 { Some(&tokens[i - 1]) } else { None };
        let next = tokens.get(i + 1);

        let prev2 = if i > 1 { Some(&tokens[i - 2]) } else { None };
        let next_is_upper_word = matches!(
            next,
            Some(FmtTok::Word(w)) if w.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        );

        // Track generic angle brackets (`Result<Unit, Error>`, `Money::<USD>`, `Decimal<18, 2>`, `impl<T>`, `fn foo<T>`)
        let is_generic_lt = matches!(tok, FmtTok::Op(s) if s == "<")
            && (matches!(prev, Some(FmtTok::Word(w)) if w.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
                || matches!(prev, Some(FmtTok::Word(w)) if w == "impl" && next_is_upper_word)
                || (matches!(prev2, Some(FmtTok::Word(w)) if w == "fn")
                    && matches!(prev, Some(FmtTok::Word(_)))
                    && next_is_upper_word));
        let is_generic_lt_turbo = matches!(tok, FmtTok::Op(s) if s == "<")
            && matches!(prev, Some(FmtTok::Op(o)) if o == "::");
        let starts_generic = is_generic_lt || is_generic_lt_turbo;
        let cur_is_unary_star =
            matches!(tok, FmtTok::Op(s) if s == "*") && is_unary_context(prev);
        let cur_is_unary_amp =
            matches!(tok, FmtTok::Op(s) if s == "&") && is_unary_context(prev);
        let cur_is_pipe = matches!(tok, FmtTok::Op(s) if s == "|");
        let cur_closes_closure = cur_is_pipe && in_closure_params;
        let cur_opens_closure = cur_is_pipe && !in_closure_params && is_unary_context(prev);

        if i > 0 {
            let need_space = if prev_was_unary_star
                || prev_was_unary_amp
                || prev_opened_closure
                || cur_closes_closure
            {
                false
            } else {
                needs_space_between(
                    prev.unwrap(),
                    tok,
                    next,
                    angle_depth,
                    starts_generic,
                    prev_closed_generic,
                )
            };
            if need_space {
                out.push(' ');
            }
        }

        let mut closed_generic_now = false;
        if starts_generic {
            angle_depth += 1;
        } else if matches!(tok, FmtTok::Op(s) if s == ">") && angle_depth > 0 {
            angle_depth -= 1;
            closed_generic_now = true;
        } else if matches!(tok, FmtTok::Op(s) if s == ">>") && angle_depth >= 2 {
            angle_depth -= 2;
            closed_generic_now = true;
        }
        prev_closed_generic = closed_generic_now;
        prev_was_unary_star = cur_is_unary_star;
        prev_was_unary_amp = cur_is_unary_amp;
        if cur_opens_closure {
            in_closure_params = true;
            prev_opened_closure = true;
        } else if cur_closes_closure {
            in_closure_params = false;
            prev_opened_closure = false;
        } else {
            prev_opened_closure = false;
        }

        match tok {
            FmtTok::Word(s) | FmtTok::Number(s) | FmtTok::Str(s) | FmtTok::Op(s) => out.push_str(s),
        }
    }
    out
}

fn is_unary_context(prev: Option<&FmtTok>) -> bool {
    match prev {
        None => true,
        Some(FmtTok::Op(op)) => matches!(
            op.as_str(),
            "(" | "[" | "{" | "," | "=" | "==" | "!=" | "<" | "<=" | ">" | ">="
                | "+" | "-" | "*" | "/" | "%" | "&&" | "||" | "|" | "^" | "&" | "~"
                | "<<" | ">>" | "!" | "->" | ":" | ";" | ".."
        ),
        Some(FmtTok::Word(w)) => matches!(w.as_str(), "return" | "if" | "while" | "discard" | "in"),
        _ => false,
    }
}

fn needs_space_between(
    prev: &FmtTok,
    cur: &FmtTok,
    next: Option<&FmtTok>,
    angle_depth: usize,
    cur_starts_generic: bool,
    prev_closed_generic: bool,
) -> bool {
    // Never space before tight punctuation
    if let FmtTok::Op(c) = cur {
        match c.as_str() {
            "," | ";" | "." | ".." | "::" | "?" | ")" | "]" | ":" => return false,
            "(" => {
                if prev_closed_generic {
                    return false;
                }
                // Space before `(` only after keywords like `if`, `while`, `return`, or binary ops
                return match prev {
                    FmtTok::Word(w) => matches!(w.as_str(), "if" | "while" | "return" | "else"),
                    FmtTok::Op(p) => {
                        !matches!(p.as_str(), "(" | "[" | "!" | "~" | "-" | "&" | "." | "::")
                    }
                    _ => false,
                };
            }
            "[" => {
                return match prev {
                    FmtTok::Word(w) => matches!(
                        w.as_str(),
                        "effects" | "return" | "in" | "if" | "while" | "match" | "else" | "discard" | "mut"
                    ),
                    FmtTok::Op(p) => !matches!(p.as_str(), "(" | "[" | ")" | "]" | "&" | "!" | "#"),
                    _ => false,
                };
            }
            "<" if cur_starts_generic => return false,
            ">" if angle_depth > 0 => return false,
            ">>" if angle_depth >= 2 => return false,
            "{" => return true,
            "}" => return !matches!(prev, FmtTok::Op(p) if p == "{"),
            _ => {}
        }
    }

    if let FmtTok::Op(p) = prev {
        match p.as_str() {
            "(" | "[" | "." | ".." | "::" | "!" | "~" | "#" => return false,
            "<" if angle_depth > 0 => return false,
            "-" => {
                // Unary minus attached to operand (`-2.5`) vs binary minus (`a - b`)
                // Checked via context: if preceded by an operator/keyword, keep tight
                let _ = next;
            }
            "," | ":" | ";" => return true,
            _ => {}
        }
    }

    // Handle unary `-` cleanly: if prev is `-`, check if it looked unary (already handled by spacing before `-`)
    if matches!(prev, FmtTok::Op(p) if p == "-")
        && matches!(cur, FmtTok::Number(_) | FmtTok::Word(_))
    {
        // Only glue `-` if we know it's unary? Wait: if previous token before `-` was tracked,
        // we don't have prev-prev here, so keep binary ` - ` unless `cur` was attached?
        // Handled cleanly below by lexing unary `-` directly in `tokenize_line`!
    }

    // Always space between words/numbers/strings/binary ops
    let _ = is_unary_context(Some(prev));
    true
}

fn tokenize_line(code: &str) -> Vec<FmtTok> {
    let bytes = code.as_bytes();
    let mut tokens: Vec<FmtTok> = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // String literal preserved verbatim
        if b == b'"' {
            let start = i;
            i += 1;
            let mut esc = false;
            while i < bytes.len() {
                let c = bytes[i];
                if esc {
                    esc = false;
                } else if c == b'\\' {
                    esc = true;
                } else if c == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            tokens.push(FmtTok::Str(code[start..i].to_string()));
            continue;
        }
        // Negative numeric literal in unary position (e.g. `-2.5`, `-10`)
        if b == b'-'
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
            && is_unary_context(tokens.last())
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'_'
                    || (bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            tokens.push(FmtTok::Number(code[start..i].to_string()));
            continue;
        }
        // Numbers (preserving exact decimal digits and suffixes like `0.100`, `0.5f64`)
        if b.is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'_'
                    || (bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            tokens.push(FmtTok::Number(code[start..i].to_string()));
            continue;
        }
        // Words / identifiers / keywords
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(FmtTok::Word(code[start..i].to_string()));
            continue;
        }
        // Two-character operators
        if i + 1 < bytes.len() {
            let pair = &code[i..i + 2];
            if matches!(
                pair,
                "->" | "=>" | "==" | "!=" | "<=" | ">=" | "<<" | ">>" | "&&" | "||" | "::" | ".."
            ) {
                tokens.push(FmtTok::Op(pair.to_string()));
                i += 2;
                continue;
            }
        }
        // Single-character operator/delimiter
        let ch = code[i..].chars().next().unwrap();
        tokens.push(FmtTok::Op(ch.to_string()));
        i += ch.len_utf8();
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_messy_velo_canonically_and_is_strictly_idempotent() {
        let messy = "\n\n// financial test\nfn  main()->Result<Unit,Error>  effects[io.stdout]{\nlet   a=0.100\nlet b=0.200  // keep comment\nlet c=a+b\nassert(c==0.300)\nlet m=Money::<USD>::new(-2.50)\nprint(m)\nreturn Ok(())\n}\n\n\n";
        let formatted = format_source(messy);
        let expected = "\
// financial test
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let a = 0.100
    let b = 0.200 // keep comment
    let c = a + b
    assert(c == 0.300)
    let m = Money::<USD>::new(-2.50)
    print(m)
    return Ok(())
}
";
        assert_eq!(formatted, expected);
        // Strict idempotence check: format(format(x)) == format(x)
        assert_eq!(format_source(&formatted), formatted);
    }

    #[test]
    fn formats_for_ranges_vec_literals_and_indexing_canonically() {
        let messy = "fn main()->Unit{\nlet mut xs=[1,2,3]\nxs[0]=10\nfor i in 0..xs.len(){\nlet v=xs[i]\n}\n}\n";
        let formatted = format_source(messy);
        let expected = "\
fn main() -> Unit {
    let mut xs = [1, 2, 3]
    xs[0] = 10
    for i in 0..xs.len() {
        let v = xs[i]
    }
}
";
        assert_eq!(formatted, expected);
        assert_eq!(format_source(&formatted), formatted);
    }

    #[test]
    fn formats_generics_traits_and_impl_blocks_canonically() {
        let messy = "trait Summary{\nfn weight(&self)->Decimal\n}\nimpl<T:Summary>Summary for Boxed<T>{\nfn weight(&self)->Decimal{\nreturn self.val.weight()\n}\n}\nfn total<T:Summary>(a:&T,b:&T)->Decimal{\nreturn a.weight()+b.weight()\n}\n";
        let formatted = format_source(messy);
        let expected = "\
trait Summary {
    fn weight(&self) -> Decimal
}
impl<T: Summary> Summary for Boxed<T> {
    fn weight(&self) -> Decimal {
        return self.val.weight()
    }
}
fn total<T: Summary>(a: &T, b: &T) -> Decimal {
    return a.weight() + b.weight()
}
";
        assert_eq!(formatted, expected);
        assert_eq!(format_source(&formatted), formatted);
    }

    #[test]
    fn formats_closures_fn_types_and_slices_canonically() {
        let messy = "fn apply(xs:&[Decimal],f:fn(Decimal)->Decimal)->Decimal{\nlet sub=xs[0..2]\nlet doubled=sub.map(|x|x*2.00).filter(|x|x>1.00)\nlet z=||42\nreturn doubled.fold(0.00,|acc,v|acc+v)\n}\n";
        let formatted = format_source(messy);
        let expected = "\
fn apply(xs: &[Decimal], f: fn(Decimal) -> Decimal) -> Decimal {
    let sub = xs[0..2]
    let doubled = sub.map(|x| x * 2.00).filter(|x| x > 1.00)
    let z = || 42
    return doubled.fold(0.00, |acc, v| acc + v)
}
";
        assert_eq!(formatted, expected);
        assert_eq!(format_source(&formatted), formatted);
    }
}
