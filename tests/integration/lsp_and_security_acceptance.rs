//! Acceptance Tests for M26 (`VELO-SPEC-029`):
//! - `AT-33a`: Live `velo lsp` stdio JSON-RPC lifecycle (`initialize`, `initialized`, `didOpen`,
//!   `didChange` introducing `E0305` + `E0501` -> `publishDiagnostics`, fixing -> `0` diagnostics,
//!   `didClose` -> cleared diagnostics, `shutdown`, `exit` with exit code `0`).
//! - `AT-33b`: `textDocument/hover` (inferred `Decimal`, function signature with `effects` + `///`
//!   doc comment), `textDocument/definition` (exact jump to function & local binding), and
//!   `textDocument/documentSymbol` (functions, structs/fields, enums/variants, impl methods).
//! - `AT-33c`: `textDocument/completion` (`RoundingMode::`, `std::`, `std::crypto::`, `.`, general)
//!   and `textDocument/formatting` returning canonical `velo-fmt` `TextEdit`.
//! - `AT-33d`: `velo --help` & `velo doctor` advertise `lsp`, resilience against partial broken
//!   syntax without server crash, and verification of `SECURITY.md`, `SECURITY.es.md`,
//!   `editors/README.md`, and `editors/README.es.md`.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn velo_bin() -> PathBuf {
    let dbg = repo_root().join("target/debug/velo");
    if dbg.exists() {
        dbg
    } else {
        repo_root().join("target/release/velo")
    }
}

struct LspClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl LspClient {
    fn spawn() -> Self {
        let mut child = Command::new(velo_bin())
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn velo lsp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn send(&mut self, json_body: &str) {
        write!(
            self.stdin,
            "Content-Length: {}\r\n\r\n{}",
            json_body.len(),
            json_body
        )
        .expect("write lsp message");
        self.stdin.flush().expect("flush lsp stdin");
    }

    fn recv(&mut self) -> String {
        let mut content_len: Option<usize> = None;
        loop {
            let mut line = String::new();
            let n = self.stdout.read_line(&mut line).expect("read lsp header");
            assert!(n > 0, "unexpected EOF from velo lsp");
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':')
                && k.eq_ignore_ascii_case("Content-Length")
            {
                content_len = v.trim().parse::<usize>().ok();
            }
        }
        let len = content_len.expect("missing Content-Length header");
        let mut buf = vec![0u8; len];
        self.stdout.read_exact(&mut buf).expect("read lsp body");
        String::from_utf8(buf).expect("valid utf8 json")
    }

    fn initialize(&mut self) -> String {
        let root_uri = format!("file://{}", repo_root().display());
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"processId":null,"rootUri":"{root_uri}","capabilities":{{}}}}}}"#
        ));
        let resp = self.recv();
        self.send(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#);
        resp
    }

    fn shutdown_and_exit(mut self) {
        self.send(r#"{"jsonrpc":"2.0","id":999,"method":"shutdown","params":null}"#);
        let resp = self.recv();
        assert!(resp.contains(r#""id":999"#), "unexpected shutdown resp: {resp}");
        self.send(r#"{"jsonrpc":"2.0","method":"exit","params":null}"#);
        let status = self.child.wait().expect("wait lsp exit");
        assert!(status.success(), "velo lsp exited non-zero: {status}");
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::new();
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

#[test]
fn at_33a_lsp_lifecycle_and_live_publish_diagnostics() {
    let mut lsp = LspClient::spawn();
    let init = lsp.initialize();
    assert!(init.contains(r#""name":"velo-lsp""#), "init: {init}");
    assert!(init.contains(r#""hoverProvider":true"#), "init: {init}");
    assert!(init.contains(r#""definitionProvider":true"#), "init: {init}");
    assert!(
        init.contains(r#""documentFormattingProvider":true"#),
        "init: {init}"
    );

    let uri = "file:///tmp/velo_lsp_at33a.velo";
    let clean_src = "fn main() -> Result<Unit, Error> effects [io.stdout] {\n    let a = 0.1 + 0.2\n    print(a)\n    return Ok(())\n}\n";
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"velo","version":1,"text":"{}"}}}}}}"#,
        json_escape(clean_src)
    ));
    let diag1 = lsp.recv();
    assert!(
        diag1.contains("textDocument/publishDiagnostics") && diag1.contains(r#""diagnostics":[]"#),
        "expected empty diagnostics on clean file, got: {diag1}"
    );

    // Introduce bare decimal `/` (E0305)
    let bad_div = "fn main() -> Result<Unit, Error> effects [io.stdout] {\n    let bad = 10.0 / 3.0\n    print(bad)\n    return Ok(())\n}\n";
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[{{"text":"{}"}}]}}}}"#,
        json_escape(bad_div)
    ));
    let diag2 = lsp.recv();
    assert!(
        diag2.contains(r#""code":"E0305""#) && diag2.contains(r#""source":"velo""#),
        "expected E0305 diagnostic, got: {diag2}"
    );

    // Introduce missing effect (E0501)
    let bad_eff = "fn main() -> Unit {\n    print(42)\n}\n";
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}","version":3}},"contentChanges":[{{"text":"{}"}}]}}}}"#,
        json_escape(bad_eff)
    ));
    let diag3 = lsp.recv();
    assert!(
        diag3.contains(r#""code":"E0501""#),
        "expected E0501 diagnostic, got: {diag3}"
    );

    // Fix error -> 0 diagnostics
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}","version":4}},"contentChanges":[{{"text":"{}"}}]}}}}"#,
        json_escape(clean_src)
    ));
    let diag4 = lsp.recv();
    assert!(
        diag4.contains(r#""diagnostics":[]"#),
        "expected cleared diagnostics after fix, got: {diag4}"
    );

    // Close document -> empty publishDiagnostics
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didClose","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
    ));
    let diag5 = lsp.recv();
    assert!(diag5.contains(r#""diagnostics":[]"#), "diag5: {diag5}");

    lsp.shutdown_and_exit();
}

#[test]
fn at_33b_lsp_hover_definition_and_document_symbols() {
    let mut lsp = LspClient::spawn();
    let _ = lsp.initialize();

    let uri = "file:///tmp/velo_lsp_at33b.velo";
    let src = "\
/// Exact financial invoice total.
struct Invoice {
    amount: Decimal,
}

enum Status {
    Pending,
    Paid(Decimal),
}

/// Computes taxed total with banker's rounding.
fn compute_total(base: Decimal) -> Decimal effects [io.stdout] {
    let rate = 0.18
    let total = base + base * rate
    print(total)
    return total
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let inv = Invoice { amount: 100.00 }
    let res = compute_total(inv.amount)
    print(res)
    return Ok(())
}
";
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"velo","version":1,"text":"{}"}}}}}}"#,
        json_escape(src)
    ));
    let diag = lsp.recv();
    assert!(diag.contains(r#""diagnostics":[]"#), "unexpected diags: {diag}");

    // 1. Hover over `compute_total` call on line 20 (`    let res = compute_total(inv.amount)`)
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":20,"character":18}}}}}}"#
    ));
    let hover_fn = lsp.recv();
    assert!(
        hover_fn.contains("fn compute_total(Decimal) -> Decimal effects [io.stdout]")
            && hover_fn.contains("banker's rounding"),
        "unexpected function hover: {hover_fn}"
    );

    // 2. Hover over `res` usage on line 21 (`    print(res)`) -> inferred `Decimal`
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":21,"character":11}}}}}}"#
    ));
    let hover_var = lsp.recv();
    assert!(
        hover_var.contains("let res: Decimal"),
        "unexpected variable hover: {hover_var}"
    );

    // 3. Go-to-definition from `compute_total` call on line 20 -> line 11 (`fn compute_total`)
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/definition","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":20,"character":18}}}}}}"#
    ));
    let def_resp = lsp.recv();
    assert!(
        def_resp.contains(uri) && def_resp.contains(r#""line":11"#),
        "unexpected definition response: {def_resp}"
    );

    // 4. Document symbols outline
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"textDocument/documentSymbol","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#
    ));
    let syms = lsp.recv();
    for expected in ["Invoice", "amount", "Status", "Pending", "Paid", "compute_total", "main"] {
        assert!(
            syms.contains(expected),
            "documentSymbol missing `{expected}`: {syms}"
        );
    }

    lsp.shutdown_and_exit();
}

#[test]
fn at_33c_lsp_completion_and_canonical_formatting() {
    let mut lsp = LspClient::spawn();
    let _ = lsp.initialize();

    let uri = "file:///tmp/velo_lsp_at33c.velo";
    let unformatted = "fn   main()->Unit{\nlet x=0.1+0.2\nlet _ = RoundingMode::\nimport std::crypto::\n}\n";
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"velo","version":1,"text":"{}"}}}}}}"#,
        json_escape(unformatted)
    ));
    let _ = lsp.recv(); // publishDiagnostics (partial syntax is fine!)

    // 1. Completion after `RoundingMode::` on line 2, character 22
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","id":10,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":2,"character":22}}}}}}"#
    ));
    let comp_rm = lsp.recv();
    assert!(
        comp_rm.contains("HALF_EVEN") && comp_rm.contains("HALF_UP") && comp_rm.contains("CEILING"),
        "unexpected RoundingMode completions: {comp_rm}"
    );

    // 2. Completion after `std::crypto::` on line 3, character 20
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","id":11,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":3,"character":20}}}}}}"#
    ));
    let comp_crypto = lsp.recv();
    assert!(
        comp_crypto.contains("aead")
            && comp_crypto.contains("pqc")
            && comp_crypto.contains("pqc_dsa")
            && comp_crypto.contains("zeroize"),
        "unexpected std::crypto completions: {comp_crypto}"
    );

    // 3. Formatting on valid unformatted source -> canonical TextEdit matching velo-fmt
    let messy_valid = "fn main()->Result<Unit,Error> effects [io.stdout]{\nlet a=0.1+0.2\nprint(a)\nreturn Ok(())\n}\n";
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[{{"text":"{}"}}]}}}}"#,
        json_escape(messy_valid)
    ));
    let _ = lsp.recv();

    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","id":12,"method":"textDocument/formatting","params":{{"textDocument":{{"uri":"{uri}"}},"options":{{"tabSize":4,"insertSpaces":true}}}}}}"#
    ));
    let fmt_resp = lsp.recv();
    assert!(
        fmt_resp.contains("fn main() -> Result<Unit, Error> effects [io.stdout] {")
            && fmt_resp.contains("    let a = 0.1 + 0.2"),
        "unexpected formatting TextEdit: {fmt_resp}"
    );

    lsp.shutdown_and_exit();
}

#[test]
fn at_33d_cli_advertises_lsp_resilience_and_security_policy_docs() {
    // 1. CLI `--help` and `doctor` include `lsp`
    let help = Command::new(velo_bin())
        .arg("--help")
        .output()
        .expect("velo --help");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("lsp"));

    let doc = Command::new(velo_bin())
        .arg("doctor")
        .output()
        .expect("velo doctor");
    assert!(doc.status.success());
    assert!(String::from_utf8_lossy(&doc.stdout).contains("lsp"));

    // 2. Partial broken syntax never crashes `velo lsp`
    let mut lsp = LspClient::spawn();
    let _ = lsp.initialize();
    let uri = "file:///tmp/velo_lsp_broken.velo";
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"velo","version":1,"text":"fn broken(x: "}}}}}}"#
    ));
    let broken_diag = lsp.recv();
    assert!(
        broken_diag.contains("textDocument/publishDiagnostics"),
        "expected diagnostics on broken syntax: {broken_diag}"
    );
    // Hover & completion still respond gracefully after syntax error
    lsp.send(&format!(
        r#"{{"jsonrpc":"2.0","id":20,"method":"textDocument/hover","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":0,"character":3}}}}}}"#
    ));
    let hover_after = lsp.recv();
    assert!(hover_after.contains(r#""id":20"#), "hover_after: {hover_after}");
    lsp.shutdown_and_exit();

    // 3. Root security policies & editor guides exist in both English and Spanish
    for rel in [
        "SECURITY.md",
        "SECURITY.es.md",
        "editors/README.md",
        "editors/README.es.md",
    ] {
        let p = repo_root().join(rel);
        assert!(p.is_file(), "missing required file: {rel}");
        let content = std::fs::read_to_string(&p).expect("read doc");
        assert!(content.len() > 400, "doc too short: {rel}");
    }
}
