//! Official zero-dependency VELO Language Server (`velo lsp`, LSP 3.17 over stdio)
//! implementing `VELO-SPEC-029` directly on top of `velo-driver` and `velo-fmt`.

use crate::json::Json;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use velo_ast as ast;
use velo_diagnostics::Severity;
use velo_driver::{AnalysisSnapshot, CompileOptions, Profile, analyze_source_with_path};
use velo_fmt::format_source;
use velo_resolve::SymbolKind;
use velo_span::{FileId, SourceFile, Span};
use velo_vpm::VeloManifest;

struct OpenDoc {
    uri: String,
    text: String,
    snapshot: AnalysisSnapshot,
}

struct LspServer {
    docs: HashMap<String, OpenDoc>,
    workspace_root: Option<PathBuf>,
    shutdown_requested: bool,
}

impl LspServer {
    fn new() -> Self {
        Self {
            docs: HashMap::new(),
            workspace_root: None,
            shutdown_requested: false,
        }
    }

    fn options_for(&self, path: Option<&Path>) -> CompileOptions {
        let mut opts = CompileOptions::default();
        if let Some(p) = path
            && let Some((_, manifest)) = VeloManifest::find_project_root(p)
        {
            opts.profile = match manifest.profile.as_str() {
                "pro" => Profile::Pro,
                "systems" => Profile::Systems,
                _ => Profile::Easy,
            };
        }
        opts
    }

    fn analyze_doc(&self, uri: &str, text: String) -> OpenDoc {
        let path = uri_to_path(uri);
        let opts = self.options_for(path.as_deref());
        let display_name = path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| uri.to_string());
        let snapshot = analyze_source_with_path(display_name, text.clone(), path.as_deref(), opts);
        OpenDoc {
            uri: uri.to_string(),
            text,
            snapshot,
        }
    }

    fn diagnostics_notification(&self, doc: &OpenDoc) -> Json {
        let mut items = Vec::new();
        if let Some(root_file) = doc.snapshot.source_map.get(FileId(0)) {
            for diag in doc.snapshot.diagnostics.items() {
                if diag.primary_span.file != FileId(0) {
                    continue;
                }
                let sev = match diag.severity {
                    Severity::Error => 1,
                    Severity::Warning => 2,
                    Severity::Note => 3,
                };
                let mut msg = diag.message.clone();
                if let Some(help) = &diag.help {
                    msg.push_str("\nhelp: ");
                    msg.push_str(help);
                }
                items.push(Json::obj(vec![
                    ("range", span_to_lsp_range(root_file, diag.primary_span)),
                    ("severity", Json::Int(sev)),
                    ("code", Json::Str(diag.code.to_string())),
                    ("source", Json::Str("velo".to_string())),
                    ("message", Json::Str(msg)),
                ]));
            }
        }
        Json::obj(vec![
            ("jsonrpc", Json::Str("2.0".to_string())),
            (
                "method",
                Json::Str("textDocument/publishDiagnostics".to_string()),
            ),
            (
                "params",
                Json::obj(vec![
                    ("uri", Json::Str(doc.uri.clone())),
                    ("diagnostics", Json::Array(items)),
                ]),
            ),
        ])
    }

    fn clear_diagnostics_notification(&self, uri: &str) -> Json {
        Json::obj(vec![
            ("jsonrpc", Json::Str("2.0".to_string())),
            (
                "method",
                Json::Str("textDocument/publishDiagnostics".to_string()),
            ),
            (
                "params",
                Json::obj(vec![
                    ("uri", Json::Str(uri.to_string())),
                    ("diagnostics", Json::Array(Vec::new())),
                ]),
            ),
        ])
    }

    fn handle_initialize(&mut self, params: Option<&Json>) -> Json {
        if let Some(p) = params {
            if let Some(root_uri) = p.get("rootUri").and_then(Json::as_str) {
                self.workspace_root = uri_to_path(root_uri);
            } else if let Some(root_path) = p.get("rootPath").and_then(Json::as_str) {
                self.workspace_root = Some(PathBuf::from(root_path));
            }
        }
        Json::obj(vec![
            (
                "capabilities",
                Json::obj(vec![
                    ("textDocumentSync", Json::Int(1)), // Full document sync
                    ("hoverProvider", Json::Bool(true)),
                    ("definitionProvider", Json::Bool(true)),
                    ("documentFormattingProvider", Json::Bool(true)),
                    ("documentSymbolProvider", Json::Bool(true)),
                    (
                        "completionProvider",
                        Json::obj(vec![(
                            "triggerCharacters",
                            Json::Array(vec![
                                Json::Str(".".to_string()),
                                Json::Str(":".to_string()),
                            ]),
                        )]),
                    ),
                ]),
            ),
            (
                "serverInfo",
                Json::obj(vec![
                    ("name", Json::Str("velo-lsp".to_string())),
                    ("version", Json::Str(env!("CARGO_PKG_VERSION").to_string())),
                ]),
            ),
        ])
    }

    fn handle_hover(&self, params: Option<&Json>) -> Json {
        let Some((doc, offset)) = self.doc_and_offset(params) else {
            return Json::Null;
        };
        let Some(root_file) = doc.snapshot.source_map.get(FileId(0)) else {
            return Json::Null;
        };

        let mut hover_md: Option<(String, Span)> = None;

        // 1. Prefer exact resolved symbol / expression from linked AST + CheckedProgram
        if let (Some(prog), Some(res), Some(checked)) = (
            doc.snapshot.linked_program.as_ref(),
            doc.snapshot.resolution.as_ref(),
            doc.snapshot.checked.as_ref(),
        ) && let Some((node_id, span, name_hint)) = find_deepest_node_at(prog, offset)
        {
            if let Some(sym) = res.lookup_node(node_id) {
                let md = format_symbol_hover(sym, checked, &doc.snapshot.root_program, &doc.text);
                hover_md = Some((md, span));
            } else if let Some(ty) = checked.expr_types.get(&node_id) {
                let header = if let Some(nm) = name_hint {
                    format!("```velo\n{nm}: {ty}\n```")
                } else {
                    format!("```velo\n{ty}\n```")
                };
                hover_md = Some((header, span));
            }
        }

        // 2. Fallback to root AST declarations / builtin hover by word under cursor
        if hover_md.is_none()
            && let Some((word, w_span)) = word_at_offset(&doc.text, offset)
        {
            if let Some(md) = hover_from_root_program(&word, &doc.snapshot.root_program, &doc.text) {
                hover_md = Some((md, w_span));
            } else if let Some(md) = builtin_hover(&word) {
                hover_md = Some((md.to_string(), w_span));
            }
        }

        let Some((markdown, span)) = hover_md else {
            return Json::Null;
        };
        Json::obj(vec![
            (
                "contents",
                Json::obj(vec![
                    ("kind", Json::Str("markdown".to_string())),
                    ("value", Json::Str(markdown)),
                ]),
            ),
            ("range", span_to_lsp_range(root_file, span)),
        ])
    }

    fn handle_definition(&self, params: Option<&Json>) -> Json {
        let Some((doc, offset)) = self.doc_and_offset(params) else {
            return Json::Null;
        };

        let mut target_span: Option<Span> = None;

        if let (Some(prog), Some(res)) = (
            doc.snapshot.linked_program.as_ref(),
            doc.snapshot.resolution.as_ref(),
        ) && let Some((node_id, _, _)) = find_deepest_node_at(prog, offset)
            && let Some(sym) = res.lookup_node(node_id)
            && sym.kind != SymbolKind::Builtin
            && sym.span != Span::DUMMY
        {
            target_span = Some(sym.span);
        }

        // Fallback: match identifier under cursor against top-level declarations in root AST
        if target_span.is_none()
            && let Some((word, _)) = word_at_offset(&doc.text, offset)
        {
            target_span = find_root_decl_span(&word, &doc.snapshot.root_program);
        }

        let Some(span) = target_span else {
            return Json::Null;
        };
        let Some(target_file) = doc.snapshot.source_map.get(span.file) else {
            return Json::Null;
        };
        let target_uri = if span.file == FileId(0) {
            doc.uri.clone()
        } else {
            self.resolve_source_file_uri(&target_file.name, &doc.uri)
        };
        Json::obj(vec![
            ("uri", Json::Str(target_uri)),
            ("range", span_to_lsp_range(target_file, span)),
        ])
    }

    fn resolve_source_file_uri(&self, file_name: &str, fallback_uri: &str) -> String {
        let p = Path::new(file_name);
        if p.is_absolute() {
            return path_to_uri(p);
        }
        if let Some(root) = &self.workspace_root {
            let joined = root.join(p);
            if joined.exists() {
                return path_to_uri(&joined);
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            let joined = cwd.join(p);
            if joined.exists() {
                return path_to_uri(&joined);
            }
        }
        fallback_uri.to_string()
    }

    fn handle_formatting(&self, params: Option<&Json>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(Json::as_str)
        else {
            return Json::Array(Vec::new());
        };
        let Some(doc) = self.docs.get(uri) else {
            return Json::Array(Vec::new());
        };
        let formatted = format_source(&doc.text);
        if formatted == doc.text {
            return Json::Array(Vec::new());
        }
        Json::Array(vec![Json::obj(vec![
            ("range", full_doc_range(&doc.text)),
            ("newText", Json::Str(formatted)),
        ])])
    }

    fn handle_document_symbol(&self, params: Option<&Json>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(Json::as_str)
        else {
            return Json::Array(Vec::new());
        };
        let Some(doc) = self.docs.get(uri) else {
            return Json::Array(Vec::new());
        };
        let root_file = SourceFile::new(FileId(0), uri, doc.text.clone());
        let mut syms = Vec::new();
        for item in &doc.snapshot.root_program.items {
            match item {
                ast::Item::Function(f) => {
                    syms.push(lsp_doc_symbol(
                        &f.name.name,
                        12, // Function
                        &root_file,
                        f.span,
                        f.name.span,
                        Vec::new(),
                    ));
                }
                ast::Item::Struct(s) => {
                    let children = s
                        .fields
                        .iter()
                        .map(|fl| {
                            lsp_doc_symbol(
                                &fl.name.name,
                                8, // Field
                                &root_file,
                                fl.span,
                                fl.name.span,
                                Vec::new(),
                            )
                        })
                        .collect();
                    syms.push(lsp_doc_symbol(
                        &s.name.name,
                        23, // Struct
                        &root_file,
                        s.span,
                        s.name.span,
                        children,
                    ));
                }
                ast::Item::Enum(e) => {
                    let children = e
                        .variants
                        .iter()
                        .map(|v| {
                            lsp_doc_symbol(
                                &v.name.name,
                                22, // EnumMember
                                &root_file,
                                v.span,
                                v.name.span,
                                Vec::new(),
                            )
                        })
                        .collect();
                    syms.push(lsp_doc_symbol(
                        &e.name.name,
                        10, // Enum
                        &root_file,
                        e.span,
                        e.name.span,
                        children,
                    ));
                }
                ast::Item::Trait(tr) => {
                    let children = tr
                        .methods
                        .iter()
                        .map(|m| {
                            lsp_doc_symbol(
                                &m.name.name,
                                6, // Method
                                &root_file,
                                m.span,
                                m.name.span,
                                Vec::new(),
                            )
                        })
                        .collect();
                    syms.push(lsp_doc_symbol(
                        &tr.name.name,
                        11, // Interface
                        &root_file,
                        tr.span,
                        tr.name.span,
                        children,
                    ));
                }
                ast::Item::Impl(imp) => {
                    let label = match &imp.trait_name {
                        Some(tr) => format!("impl {} for {}", tr.name, imp.target.name),
                        None => format!("impl {}", imp.target.name),
                    };
                    let children = imp
                        .methods
                        .iter()
                        .map(|m| {
                            lsp_doc_symbol(
                                &m.name.name,
                                6, // Method
                                &root_file,
                                m.span,
                                m.name.span,
                                Vec::new(),
                            )
                        })
                        .collect();
                    syms.push(lsp_doc_symbol(
                        &label,
                        5, // Class/Impl
                        &root_file,
                        imp.span,
                        imp.target.span,
                        children,
                    ));
                }
                ast::Item::Const(c) => {
                    syms.push(lsp_doc_symbol(
                        &c.name.name,
                        14, // Constant
                        &root_file,
                        c.span,
                        c.name.span,
                        Vec::new(),
                    ));
                }
                ast::Item::TypeAlias(t) => {
                    syms.push(lsp_doc_symbol(
                        &t.name.name,
                        26, // TypeParameter/Alias
                        &root_file,
                        t.span,
                        t.name.span,
                        Vec::new(),
                    ));
                }
                ast::Item::ExternBlock(eb) => {
                    for ef in &eb.functions {
                        syms.push(lsp_doc_symbol(
                            &ef.name.name,
                            12,
                            &root_file,
                            ef.span,
                            ef.name.span,
                            Vec::new(),
                        ));
                    }
                }
                ast::Item::Import(_) => {}
            }
        }
        Json::Array(syms)
    }

    fn handle_completion(&self, params: Option<&Json>) -> Json {
        let Some((doc, offset)) = self.doc_and_offset(params) else {
            return Json::Array(Vec::new());
        };
        let prefix = &doc.text[..(offset as usize).min(doc.text.len())];
        let trimmed = prefix.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');

        let mut items = Vec::new();
        let mut seen = HashSet::new();

        if trimmed.ends_with("RoundingMode::") {
            for (name, detail) in [
                ("HALF_UP", "Round ties away from zero"),
                ("HALF_EVEN", "Banker's rounding (ties to even)"),
                ("DOWN", "Truncate toward zero"),
                ("UP", "Round away from zero"),
                ("FLOOR", "Round toward negative infinity"),
                ("CEILING", "Round toward positive infinity"),
            ] {
                push_completion(&mut items, &mut seen, name, 20, detail);
            }
            return Json::Array(items);
        }

        if trimmed.ends_with("std::crypto::") {
            for (name, kind, detail) in [
                ("aead", 9, "RFC 8439 ChaCha20-Poly1305 AEAD"),
                ("pqc", 9, "NIST FIPS 203 ML-KEM-768 + VPQ envelopes"),
                ("pqc_dsa", 9, "NIST FIPS 204 ML-DSA-65 signatures"),
                ("random_bytes", 3, "OS/WASI CSPRNG (effects [crypto.random])"),
                ("zeroize", 3, "Volatile constant-time secret wipe"),
                ("ct_eq", 3, "Constant-time byte-slice equality"),
                ("ct_select_u8", 3, "Branchless constant-time UInt8 select"),
                ("ct_select_i16", 3, "Branchless constant-time Int16 select"),
                ("ct_select_u32", 3, "Branchless constant-time UInt32 select"),
            ] {
                push_completion(&mut items, &mut seen, name, kind, detail);
            }
            return Json::Array(items);
        }

        if trimmed.ends_with("std::") {
            for (name, detail) in [
                ("math", "Pure-VELO numeric & decimal utilities"),
                ("finance", "Exact financial formulas (tax, interest, discounts)"),
                ("random", "Random numbers, shuffle and choice (not for secrets)"),
                ("text", "CSV and deterministic text utilities"),
                ("time", "Dates, due dates and the current time (UTC)"),
                ("hash", "Pure-VELO FIPS 180-4 SHA-256"),
                ("sha3", "Pure-VELO NIST FIPS 202 SHA-3 & SHAKE"),
                ("testing", "Property-based testing (Rng, shrinking, test_seed)"),
                ("fs", "Default-Deny file system operations"),
                ("io", "Standard error and stdin operations"),
                ("env", "Sandboxed CLI args and environment variables"),
                ("process", "Explicit process termination"),
                ("crypto", "OS CSPRNG, volatile zeroize, constant-time ops"),
            ] {
                push_completion(&mut items, &mut seen, name, 9, detail);
            }
            return Json::Array(items);
        }

        if trimmed.ends_with('.') {
            for (name, detail) in [
                ("div_round", "Exact decimal division with rounding mode"),
                ("div_exact", "Exact terminating decimal division"),
                ("to_string", "Text of a number or Bool, as printed"),
                ("round", "Round Decimal to scale with RoundingMode"),
                ("unwrap", "Unwrap Ok/Some value (traps on Err/None)"),
                ("unwrap_or", "Unwrap value or return fallback"),
                ("as_slice", "Borrow immutable slice &[T]"),
                ("as_mut_slice", "Borrow mutable slice &mut [T]"),
                ("as_bytes", "Convert String to UTF-8 Bytes"),
                ("len", "Number of elements / bytes"),
                ("is_empty", "Returns true if empty"),
                ("push", "Append element to Vec/Bytes"),
                ("pop", "Pop last element as Option<T>"),
                ("map", "Transform elements with closure"),
                ("filter", "Keep elements matching predicate"),
                ("fold", "Reduce elements left-to-right"),
                ("amount", "Extract exact Decimal from Money<C>"),
                ("reset_zeroize", "Wipe Arena buffer and reset offset to 0"),
            ] {
                push_completion(&mut items, &mut seen, name, 2, detail);
            }
            if let Some(checked) = &doc.snapshot.checked {
                for ((ty_name, mname), msig) in &checked.methods {
                    let detail = format!("method on {ty_name} -> {}", msig.return_type);
                    push_completion(&mut items, &mut seen, mname, 2, &detail);
                }
            }
            return Json::Array(items);
        }

        // General completions: current document symbols + core types + keywords
        for item in &doc.snapshot.root_program.items {
            match item {
                ast::Item::Function(f) => {
                    push_completion(&mut items, &mut seen, &f.name.name, 3, "fn")
                }
                ast::Item::Struct(s) => {
                    push_completion(&mut items, &mut seen, &s.name.name, 22, "struct")
                }
                ast::Item::Enum(e) => {
                    push_completion(&mut items, &mut seen, &e.name.name, 13, "enum")
                }
                ast::Item::Trait(t) => {
                    push_completion(&mut items, &mut seen, &t.name.name, 8, "trait")
                }
                ast::Item::Const(c) => {
                    push_completion(&mut items, &mut seen, &c.name.name, 21, "const")
                }
                _ => {}
            }
        }
        if let Some(res) = &doc.snapshot.resolution {
            for sym in &res.symbols {
                if sym.span.file == FileId(0) && !sym.name.starts_with("__") {
                    let kind = match sym.kind {
                        SymbolKind::Function | SymbolKind::ExternFunction => 3,
                        SymbolKind::Local { .. } | SymbolKind::Param => 6,
                        SymbolKind::Struct => 22,
                        SymbolKind::Enum => 13,
                        SymbolKind::Trait => 8,
                        SymbolKind::Const => 21,
                        _ => 1,
                    };
                    push_completion(&mut items, &mut seen, &sym.name, kind, "local symbol");
                }
            }
        }

        for (ty, detail) in [
            ("Decimal", "Native 128-bit exact base-10 decimal"),
            ("Money", "Currency-safe financial amount Money<C>"),
            ("RoundingMode", "Explicit decimal rounding strategy"),
            ("Result", "Result<T, E> mandatory error handling"),
            ("Option", "Option<T> (Some / None)"),
            ("Bytes", "Contiguous Vec<UInt8> byte buffer"),
            ("Vec", "Bounds-checked dynamic vector Vec<T>"),
            ("Box", "Owned single-pointer heap allocation Box<T>"),
            ("HashMap", "Deterministic insertion-ordered HashMap<K, V>"),
            ("HashSet", "Deterministic insertion-ordered HashSet<T>"),
            ("Arena", "Deterministic bump allocator with NLL safety"),
            ("TaskGroup", "Structured concurrency group (fail_fast)"),
            ("Int8", "8-bit signed integer"),
            ("Int16", "16-bit signed integer"),
            ("Int32", "32-bit signed integer"),
            ("Int64", "64-bit signed integer"),
            ("UInt8", "8-bit unsigned integer"),
            ("UInt16", "16-bit unsigned integer"),
            ("UInt32", "32-bit unsigned integer"),
            ("UInt64", "64-bit unsigned integer"),
            ("String", "UTF-8 string"),
            ("Bool", "Boolean"),
            ("Unit", "Unit type ()"),
            ("Error", "Standard runtime error with status code"),
        ] {
            push_completion(&mut items, &mut seen, ty, 25, detail);
        }

        for kw in [
            "fn", "let", "mut", "struct", "enum", "trait", "impl", "match", "if", "else", "while",
            "for", "in", "return", "import", "pub", "effects", "unsafe", "assert", "discard",
            "const", "type", "extern",
        ] {
            push_completion(&mut items, &mut seen, kw, 14, "keyword");
        }

        Json::Array(items)
    }

    fn doc_and_offset(&self, params: Option<&Json>) -> Option<(&OpenDoc, u32)> {
        let p = params?;
        let uri = p.get("textDocument")?.get("uri")?.as_str()?;
        let pos = p.get("position")?;
        let line = pos.get("line")?.as_i64()? as u32;
        let ch = pos.get("character")?.as_i64()? as u32;
        let doc = self.docs.get(uri)?;
        let offset = lsp_pos_to_offset(&doc.text, line, ch);
        Some((doc, offset))
    }
}

pub fn run_lsp() -> ExitCode {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = LspServer::new();

    while let Some(raw_msg) = read_lsp_message(&mut reader) {
        let Ok(msg) = Json::parse(&raw_msg) else {
            continue;
        };
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Json::as_str).unwrap_or("");
        let params = msg.get("params");

        match method {
            "initialize" => {
                let result = server.handle_initialize(params);
                if let Some(req_id) = id {
                    let _ = write_lsp_message(&mut writer, &json_response(req_id, result));
                }
            }
            "initialized" => {}
            "shutdown" => {
                server.shutdown_requested = true;
                if let Some(req_id) = id {
                    let _ = write_lsp_message(&mut writer, &json_response(req_id, Json::Null));
                }
            }
            "exit" => {
                return if server.shutdown_requested {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                };
            }
            "textDocument/didOpen" => {
                if let Some(td) = params.and_then(|p| p.get("textDocument"))
                    && let (Some(uri), Some(text)) = (
                        td.get("uri").and_then(Json::as_str),
                        td.get("text").and_then(Json::as_str),
                    )
                {
                    let doc = server.analyze_doc(uri, text.to_string());
                    let notif = server.diagnostics_notification(&doc);
                    server.docs.insert(uri.to_string(), doc);
                    let _ = write_lsp_message(&mut writer, &notif);
                }
            }
            "textDocument/didChange" => {
                if let Some(p) = params
                    && let Some(uri) = p
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(Json::as_str)
                    && let Some(changes) = p.get("contentChanges").and_then(Json::as_array)
                    && let Some(last_text) = changes
                        .last()
                        .and_then(|c| c.get("text"))
                        .and_then(Json::as_str)
                {
                    let doc = server.analyze_doc(uri, last_text.to_string());
                    let notif = server.diagnostics_notification(&doc);
                    server.docs.insert(uri.to_string(), doc);
                    let _ = write_lsp_message(&mut writer, &notif);
                }
            }
            "textDocument/didSave" => {
                if let Some(p) = params
                    && let Some(uri) = p
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(Json::as_str)
                {
                    let new_text = p
                        .get("text")
                        .and_then(Json::as_str)
                        .map(ToString::to_string)
                        .or_else(|| server.docs.get(uri).map(|d| d.text.clone()));
                    if let Some(text) = new_text {
                        let doc = server.analyze_doc(uri, text);
                        let notif = server.diagnostics_notification(&doc);
                        server.docs.insert(uri.to_string(), doc);
                        let _ = write_lsp_message(&mut writer, &notif);
                    }
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("uri"))
                    .and_then(Json::as_str)
                {
                    server.docs.remove(uri);
                    let notif = server.clear_diagnostics_notification(uri);
                    let _ = write_lsp_message(&mut writer, &notif);
                }
            }
            "textDocument/hover" => {
                if let Some(req_id) = id {
                    let result = server.handle_hover(params);
                    let _ = write_lsp_message(&mut writer, &json_response(req_id, result));
                }
            }
            "textDocument/definition" => {
                if let Some(req_id) = id {
                    let result = server.handle_definition(params);
                    let _ = write_lsp_message(&mut writer, &json_response(req_id, result));
                }
            }
            "textDocument/formatting" => {
                if let Some(req_id) = id {
                    let result = server.handle_formatting(params);
                    let _ = write_lsp_message(&mut writer, &json_response(req_id, result));
                }
            }
            "textDocument/documentSymbol" => {
                if let Some(req_id) = id {
                    let result = server.handle_document_symbol(params);
                    let _ = write_lsp_message(&mut writer, &json_response(req_id, result));
                }
            }
            "textDocument/completion" => {
                if let Some(req_id) = id {
                    let result = server.handle_completion(params);
                    let _ = write_lsp_message(&mut writer, &json_response(req_id, result));
                }
            }
            _ => {
                if let Some(req_id) = id {
                    let err = Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".to_string())),
                        ("id", req_id),
                        (
                            "error",
                            Json::obj(vec![
                                ("code", Json::Int(-32601)),
                                ("message", Json::Str(format!("method not found: {method}"))),
                            ]),
                        ),
                    ]);
                    let _ = write_lsp_message(&mut writer, &err);
                }
            }
        }
    }

    ExitCode::SUCCESS
}

fn json_response(id: Json, result: Json) -> Json {
    Json::obj(vec![
        ("jsonrpc", Json::Str("2.0".to_string())),
        ("id", id),
        ("result", result),
    ])
}

fn read_lsp_message<R: BufRead>(reader: &mut R) -> Option<String> {
    let mut content_len: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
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
    let len = content_len?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

fn write_lsp_message<W: Write>(writer: &mut W, msg: &Json) -> io::Result<()> {
    let body = msg.to_json_string();
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

fn push_completion(
    items: &mut Vec<Json>,
    seen: &mut HashSet<String>,
    label: &str,
    kind: i64,
    detail: &str,
) {
    if seen.insert(label.to_string()) {
        items.push(Json::obj(vec![
            ("label", Json::Str(label.to_string())),
            ("kind", Json::Int(kind)),
            ("detail", Json::Str(detail.to_string())),
        ]));
    }
}

fn lsp_doc_symbol(
    name: &str,
    kind: i64,
    file: &SourceFile,
    range: Span,
    selection: Span,
    children: Vec<Json>,
) -> Json {
    let mut entries = vec![
        ("name", Json::Str(name.to_string())),
        ("kind", Json::Int(kind)),
        ("range", span_to_lsp_range(file, range)),
        ("selectionRange", span_to_lsp_range(file, selection)),
    ];
    if !children.is_empty() {
        entries.push(("children", Json::Array(children)));
    }
    Json::obj(entries)
}

fn offset_to_lsp_pos(file: &SourceFile, offset: u32) -> (u32, u32) {
    let lc = file.line_col(offset);
    let line_0 = lc.line.saturating_sub(1);
    let col_chars = lc.col.saturating_sub(1) as usize;
    let utf16_col = file
        .line_text(lc.line)
        .map(|lt| {
            lt.chars()
                .take(col_chars)
                .map(|c| c.len_utf16() as u32)
                .sum()
        })
        .unwrap_or(col_chars as u32);
    (line_0, utf16_col)
}

fn span_to_lsp_range(file: &SourceFile, span: Span) -> Json {
    let (sl, sc) = offset_to_lsp_pos(file, span.start);
    let end_off = span.end.max(span.start);
    let (el, ec) = offset_to_lsp_pos(file, end_off);
    Json::obj(vec![
        (
            "start",
            Json::obj(vec![("line", Json::Int(sl as i64)), ("character", Json::Int(sc as i64))]),
        ),
        (
            "end",
            Json::obj(vec![("line", Json::Int(el as i64)), ("character", Json::Int(ec as i64))]),
        ),
    ])
}

fn full_doc_range(source: &str) -> Json {
    let mut lines = 0i64;
    let mut last_line_start = 0usize;
    for (idx, b) in source.bytes().enumerate() {
        if b == b'\n' {
            lines += 1;
            last_line_start = idx + 1;
        }
    }
    let last_utf16: usize = source[last_line_start..]
        .chars()
        .map(char::len_utf16)
        .sum();
    Json::obj(vec![
        (
            "start",
            Json::obj(vec![("line", Json::Int(0)), ("character", Json::Int(0))]),
        ),
        (
            "end",
            Json::obj(vec![
                ("line", Json::Int(lines)),
                ("character", Json::Int(last_utf16 as i64)),
            ]),
        ),
    ])
}

fn lsp_pos_to_offset(source: &str, line_0: u32, char_utf16: u32) -> u32 {
    let mut byte_idx = 0usize;
    for (cur_line, line) in source.split_inclusive('\n').enumerate() {
        if cur_line as u32 == line_0 {
            let mut u16_acc = 0u32;
            for (rel_b, ch) in line.char_indices() {
                if u16_acc >= char_utf16 || ch == '\n' || ch == '\r' {
                    return (byte_idx + rel_b) as u32;
                }
                u16_acc += ch.len_utf16() as u32;
            }
            return (byte_idx + line.trim_end_matches(['\r', '\n']).len()) as u32;
        }
        byte_idx += line.len();
    }
    source.len() as u32
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let mut decoded = String::with_capacity(rest.len());
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            decoded.push(val as char);
            i += 3;
            continue;
        }
        decoded.push(bytes[i] as char);
        i += 1;
    }
    Some(PathBuf::from(decoded))
}

fn path_to_uri(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::from("file://");
    for ch in s.chars() {
        match ch {
            ' ' => out.push_str("%20"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

fn word_at_offset(source: &str, offset: u32) -> Option<(String, Span)> {
    let bytes = source.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut idx = (offset as usize).min(bytes.len().saturating_sub(1));
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    if !is_id(bytes[idx]) && idx > 0 && is_id(bytes[idx - 1]) {
        idx -= 1;
    }
    if !is_id(bytes[idx]) {
        return None;
    }
    let mut start = idx;
    while start > 0 && is_id(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < bytes.len() && is_id(bytes[end]) {
        end += 1;
    }
    Some((
        source[start..end].to_string(),
        Span::new(FileId(0), start as u32, end as u32),
    ))
}

fn extract_doc_comment(source: &str, decl_span: Span) -> Option<String> {
    let start = (decl_span.start as usize).min(source.len());
    let line_start = source[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let before = source.get(..line_start)?;
    let mut lines: Vec<&str> = before.lines().collect();
    // Ignore blank line immediately before item only if we haven't hit comments yet
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    let mut docs = Vec::new();
    while let Some(line) = lines.pop() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("///") {
            docs.push(rest.strip_prefix(' ').unwrap_or(rest));
        } else if t.starts_with("#[") {
            continue;
        } else {
            break;
        }
    }
    if docs.is_empty() {
        None
    } else {
        docs.reverse();
        Some(docs.join("\n"))
    }
}

fn span_contains(span: Span, offset: u32) -> bool {
    span.file == FileId(0) && span.start <= offset && offset < span.end.max(span.start + 1)
}

fn consider_candidate(
    best: &mut Option<(ast::NodeId, Span, Option<String>)>,
    id: ast::NodeId,
    span: Span,
    name: Option<String>,
    offset: u32,
) {
    if !span_contains(span, offset) {
        return;
    }
    let len = span.end.saturating_sub(span.start);
    let replace = match best {
        None => true,
        Some((_, best_span, _)) => len <= best_span.end.saturating_sub(best_span.start),
    };
    if replace {
        *best = Some((id, span, name));
    }
}

fn find_deepest_node_at(
    prog: &ast::Program,
    offset: u32,
) -> Option<(ast::NodeId, Span, Option<String>)> {
    let mut best = None;
    for item in &prog.items {
        visit_item(item, offset, &mut best);
    }
    best
}

fn visit_item(
    item: &ast::Item,
    offset: u32,
    best: &mut Option<(ast::NodeId, Span, Option<String>)>,
) {
    match item {
        ast::Item::Function(f) => {
            consider_candidate(best, f.id, f.name.span, Some(f.name.name.clone()), offset);
            for p in &f.params {
                consider_candidate(best, p.id, p.name.span, Some(p.name.name.clone()), offset);
            }
            visit_block(&f.body, offset, best);
        }
        ast::Item::Struct(s) => {
            consider_candidate(best, s.id, s.name.span, Some(s.name.name.clone()), offset);
        }
        ast::Item::Enum(e) => {
            consider_candidate(best, e.id, e.name.span, Some(e.name.name.clone()), offset);
        }
        ast::Item::Trait(t) => {
            consider_candidate(best, t.id, t.name.span, Some(t.name.name.clone()), offset);
        }
        ast::Item::Impl(imp) => {
            for m in &imp.methods {
                consider_candidate(best, m.id, m.name.span, Some(m.name.name.clone()), offset);
                for p in &m.params {
                    consider_candidate(best, p.id, p.name.span, Some(p.name.name.clone()), offset);
                }
                visit_block(&m.body, offset, best);
            }
        }
        ast::Item::Const(c) => {
            consider_candidate(best, c.id, c.name.span, Some(c.name.name.clone()), offset);
            visit_expr(&c.value, offset, best);
        }
        ast::Item::TypeAlias(t) => {
            consider_candidate(best, t.id, t.name.span, Some(t.name.name.clone()), offset);
        }
        ast::Item::ExternBlock(eb) => {
            for ef in &eb.functions {
                consider_candidate(best, ef.id, ef.name.span, Some(ef.name.name.clone()), offset);
            }
        }
        ast::Item::Import(_) => {}
    }
}

fn visit_block(
    block: &ast::Block,
    offset: u32,
    best: &mut Option<(ast::NodeId, Span, Option<String>)>,
) {
    if !span_contains(block.span, offset) {
        return;
    }
    for stmt in &block.stmts {
        visit_stmt(stmt, offset, best);
    }
    if let Some(tail) = &block.tail {
        visit_expr(tail, offset, best);
    }
}

fn visit_stmt(
    stmt: &ast::Stmt,
    offset: u32,
    best: &mut Option<(ast::NodeId, Span, Option<String>)>,
) {
    if !span_contains(stmt.span, offset) {
        return;
    }
    match &stmt.kind {
        ast::StmtKind::Let { name, init, .. } => {
            if let Some(id) = name {
                consider_candidate(best, stmt.id, id.span, Some(id.name.clone()), offset);
            }
            visit_expr(init, offset, best);
        }
        ast::StmtKind::Assign { target, value } => {
            if let ast::AssignTarget::Index { index, .. } = target {
                visit_expr(index, offset, best);
            }
            visit_expr(value, offset, best);
        }
        ast::StmtKind::Return(Some(e)) | ast::StmtKind::Discard(e) | ast::StmtKind::Expr(e) => {
            visit_expr(e, offset, best);
        }
        ast::StmtKind::Assert { cond, message } => {
            visit_expr(cond, offset, best);
            if let Some(m) = message {
                visit_expr(m, offset, best);
            }
        }
        ast::StmtKind::While { cond, body } => {
            visit_expr(cond, offset, best);
            visit_block(body, offset, best);
        }
        ast::StmtKind::For { var, iter, body } => {
            consider_candidate(best, stmt.id, var.span, Some(var.name.clone()), offset);
            match iter {
                ast::ForIter::Range { start, end } => {
                    visit_expr(start, offset, best);
                    visit_expr(end, offset, best);
                }
                ast::ForIter::Collection(e) => visit_expr(e, offset, best),
            }
            visit_block(body, offset, best);
        }
        ast::StmtKind::Return(None) | ast::StmtKind::Break | ast::StmtKind::Continue => {}
    }
}

fn visit_expr(
    expr: &ast::Expr,
    offset: u32,
    best: &mut Option<(ast::NodeId, Span, Option<String>)>,
) {
    if !span_contains(expr.span, offset) {
        return;
    }
    let hint = match &expr.kind {
        ast::ExprKind::Path { segments, .. } => segments.last().map(|s| s.name.clone()),
        ast::ExprKind::MethodCall { method, .. } => Some(method.name.clone()),
        ast::ExprKind::Field { field, .. } => Some(field.name.clone()),
        ast::ExprKind::StructLiteral { name, .. } => Some(name.name.clone()),
        _ => None,
    };
    consider_candidate(best, expr.id, expr.span, hint, offset);
    match &expr.kind {
        ast::ExprKind::Unary { operand, .. }
        | ast::ExprKind::Cast { expr: operand, .. }
        | ast::ExprKind::Try(operand) => visit_expr(operand, offset, best),
        ast::ExprKind::Binary { lhs, rhs, .. } => {
            visit_expr(lhs, offset, best);
            visit_expr(rhs, offset, best);
        }
        ast::ExprKind::Call { callee, args } => {
            visit_expr(callee, offset, best);
            for a in args {
                visit_expr(a, offset, best);
            }
        }
        ast::ExprKind::MethodCall { receiver, args, .. } => {
            visit_expr(receiver, offset, best);
            for a in args {
                visit_expr(a, offset, best);
            }
        }
        ast::ExprKind::Field { receiver, .. } | ast::ExprKind::TupleIndex { receiver, .. } => {
            visit_expr(receiver, offset, best);
        }
        ast::ExprKind::StructLiteral { fields, .. } => {
            for f in fields {
                visit_expr(&f.value, offset, best);
            }
        }
        ast::ExprKind::Tuple(es) | ast::ExprKind::ArrayLiteral(es) => {
            for e in es {
                visit_expr(e, offset, best);
            }
        }
        ast::ExprKind::Index { receiver, index } => {
            visit_expr(receiver, offset, best);
            visit_expr(index, offset, best);
        }
        ast::ExprKind::Slice {
            receiver,
            start,
            end,
        } => {
            visit_expr(receiver, offset, best);
            visit_expr(start, offset, best);
            visit_expr(end, offset, best);
        }
        ast::ExprKind::Closure { params, body, .. } => {
            for p in params {
                consider_candidate(best, p.id, p.name.span, Some(p.name.name.clone()), offset);
            }
            visit_expr(body, offset, best);
        }
        ast::ExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            visit_expr(cond, offset, best);
            visit_block(then_branch, offset, best);
            if let Some(eb) = else_branch {
                visit_expr(eb, offset, best);
            }
        }
        ast::ExprKind::Match { scrutinee, arms } => {
            visit_expr(scrutinee, offset, best);
            for arm in arms {
                visit_expr(&arm.body, offset, best);
            }
        }
        ast::ExprKind::Block(b) | ast::ExprKind::UnsafeBlock(b) => visit_block(b, offset, best),
        ast::ExprKind::Literal(_) | ast::ExprKind::Path { .. } | ast::ExprKind::Error => {}
    }
}

fn format_symbol_hover(
    sym: &velo_resolve::SymbolInfo,
    checked: &velo_semantic::CheckedProgram,
    root_program: &ast::Program,
    root_source: &str,
) -> String {
    let clean_name = demangle_name(&sym.name);
    let mut header = match sym.kind {
        SymbolKind::Function | SymbolKind::ExternFunction => {
            if let Some(sig) = checked
                .fn_signatures
                .get(&sym.name)
                .or_else(|| checked.extern_fns.get(&sym.name))
            {
                let params: Vec<String> = sig.params.iter().map(|t| t.to_string()).collect();
                let effs = find_fn_effects(&clean_name, root_program);
                if effs.is_empty() {
                    format!("fn {clean_name}({}) -> {}", params.join(", "), sig.return_type)
                } else {
                    format!(
                        "fn {clean_name}({}) -> {} effects [{}]",
                        params.join(", "),
                        sig.return_type,
                        effs.join(", ")
                    )
                }
            } else {
                format!("fn {clean_name}")
            }
        }
        SymbolKind::Local { mutable } => {
            let kw = if mutable { "let mut" } else { "let" };
            match checked.symbol_types.get(&sym.id) {
                Some(ty) => format!("{kw} {clean_name}: {ty}"),
                None => format!("{kw} {clean_name}"),
            }
        }
        SymbolKind::Param => match checked.symbol_types.get(&sym.id) {
            Some(ty) => format!("(param) {clean_name}: {ty}"),
            None => format!("(param) {clean_name}"),
        },
        SymbolKind::Struct => {
            if let Some(info) = checked.structs.get(&sym.name) {
                let fields: Vec<String> = info
                    .fields
                    .iter()
                    .map(|(fnm, fty)| format!("    {fnm}: {fty},"))
                    .collect();
                format!("struct {clean_name} {{\n{}\n}}", fields.join("\n"))
            } else {
                format!("struct {clean_name}")
            }
        }
        SymbolKind::Enum => {
            if let Some(info) = checked.enums.get(&sym.name) {
                let vars: Vec<String> = info
                    .variants
                    .iter()
                    .map(|v| {
                        if v.fields.is_empty() {
                            format!("    {},", v.name)
                        } else {
                            let fs: Vec<String> = v.fields.iter().map(|t| t.to_string()).collect();
                            format!("    {}({}),", v.name, fs.join(", "))
                        }
                    })
                    .collect();
                format!("enum {clean_name} {{\n{}\n}}", vars.join("\n"))
            } else {
                format!("enum {clean_name}")
            }
        }
        SymbolKind::Trait => format!("trait {clean_name}"),
        SymbolKind::Const => match checked.symbol_types.get(&sym.id) {
            Some(ty) => format!("const {clean_name}: {ty}"),
            None => format!("const {clean_name}"),
        },
        SymbolKind::TypeAlias => format!("type {clean_name}"),
        SymbolKind::Builtin => {
            if let Some(doc) = builtin_hover(&clean_name) {
                return doc.to_string();
            }
            format!("builtin {clean_name}")
        }
    };

    header = format!("```velo\n{header}\n```");
    if sym.span.file == FileId(0)
        && let Some(doc) = extract_doc_comment(root_source, sym.span)
    {
        header.push_str("\n\n");
        header.push_str(&doc);
    }
    header
}

fn find_fn_effects(name: &str, prog: &ast::Program) -> Vec<String> {
    for item in &prog.items {
        if let ast::Item::Function(f) = item
            && f.name.name == name
        {
            return f.effects.iter().map(ast::EffectPath::display_path).collect();
        }
    }
    Vec::new()
}

fn hover_from_root_program(name: &str, prog: &ast::Program, source: &str) -> Option<String> {
    for item in &prog.items {
        match item {
            ast::Item::Function(f) if f.name.name == name => {
                let effs: Vec<String> = f.effects.iter().map(ast::EffectPath::display_path).collect();
                let mut sig = format!("```velo\nfn {name}(...)");
                if !effs.is_empty() {
                    sig.push_str(&format!(" effects [{}]", effs.join(", ")));
                }
                sig.push_str("\n```");
                if let Some(doc) = extract_doc_comment(source, f.span) {
                    sig.push_str("\n\n");
                    sig.push_str(&doc);
                }
                return Some(sig);
            }
            ast::Item::Struct(s) if s.name.name == name => {
                let mut md = format!("```velo\nstruct {name}\n```");
                if let Some(doc) = extract_doc_comment(source, s.span) {
                    md.push_str("\n\n");
                    md.push_str(&doc);
                }
                return Some(md);
            }
            ast::Item::Enum(e) if e.name.name == name => {
                let mut md = format!("```velo\nenum {name}\n```");
                if let Some(doc) = extract_doc_comment(source, e.span) {
                    md.push_str("\n\n");
                    md.push_str(&doc);
                }
                return Some(md);
            }
            _ => {}
        }
    }
    None
}

fn find_root_decl_span(name: &str, prog: &ast::Program) -> Option<Span> {
    for item in &prog.items {
        match item {
            ast::Item::Function(f) if f.name.name == name => return Some(f.name.span),
            ast::Item::Struct(s) if s.name.name == name => return Some(s.name.span),
            ast::Item::Enum(e) if e.name.name == name => return Some(e.name.span),
            ast::Item::Trait(t) if t.name.name == name => return Some(t.name.span),
            ast::Item::Const(c) if c.name.name == name => return Some(c.name.span),
            ast::Item::TypeAlias(t) if t.name.name == name => return Some(t.name.span),
            _ => {}
        }
    }
    None
}

fn demangle_name(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("__m_")
        && let Some((_, sym)) = rest.rsplit_once("__")
    {
        return sym.to_string();
    }
    name.to_string()
}

fn builtin_hover(word: &str) -> Option<&'static str> {
    match word {
        "Decimal" => Some("```velo\ntype Decimal\n```\n\nNative 128-bit exact base-10 financial decimal (38 significant digits, zero `Float64`)."),
        "Money" => Some("```velo\nstruct Money<C>\n```\n\nCompile-time currency-checked monetary value (`Money<USD>`, `Money<EUR>`, etc.)."),
        "RoundingMode" => Some("```velo\nenum RoundingMode { HALF_UP, HALF_EVEN, DOWN, UP, FLOOR, CEILING }\n```\n\nExplicit rounding strategies for `.round()` and `.div_round()`."),
        "Bytes" => Some("```velo\ntype Bytes = Vec<UInt8>\n```\n\nContiguous 1-byte-per-element owned buffer for UTF-8, I/O, and cryptography."),
        "Arena" => Some("```velo\nstruct Arena\n```\n\nDeterministic bump allocator with O(1) `.reset()` / `.reset_zeroize()` and NLL borrow provenance."),
        "Box" => Some("```velo\nstruct Box<T>\n```\n\nOwned single-pointer heap allocation enabling safe recursive ADTs."),
        "TaskGroup" => Some("```velo\nstruct TaskGroup<T>\n```\n\nStructured concurrency group (`fail_fast` default, `effects [concurrency.task]`)."),
        "print" => Some("```velo\nfn print(value: T) -> Unit effects [io.stdout]\n```\n\nWrites `value` followed by a newline to standard output."),
        _ => None,
    }
}
