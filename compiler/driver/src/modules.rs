//! Multi-file module graph loader, cycle detector (`E0205`), strict `pub` privacy
//! verifier (`E0206`), `standard_library/core` registry, and AST namespace linker
//! (VELO-SPEC-012, M9).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use velo_ast as ast;
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_lexer::lex;
use velo_parser::parse_with_base_id;
use velo_span::{SourceMap, Span};
use velo_vpm::VeloManifest;

const STD_MATH_SRC: &str = include_str!("../../../standard_library/core/math.velo");
const STD_TIME_SRC: &str = include_str!("../../../standard_library/core/time.velo");
const STD_RANDOM_SRC: &str = include_str!("../../../standard_library/core/random.velo");
const STD_FINANCE_SRC: &str = include_str!("../../../standard_library/core/finance.velo");
const STD_TEXT_SRC: &str = include_str!("../../../standard_library/core/text.velo");
const STD_HASH_SRC: &str = include_str!("../../../standard_library/core/hash.velo");
const STD_FS_SRC: &str = include_str!("../../../standard_library/core/fs.velo");
const STD_IO_SRC: &str = include_str!("../../../standard_library/core/io.velo");
const STD_ENV_SRC: &str = include_str!("../../../standard_library/core/env.velo");
const STD_PROCESS_SRC: &str = include_str!("../../../standard_library/core/process.velo");
const STD_CRYPTO_SRC: &str = include_str!("../../../standard_library/core/crypto.velo");
const STD_SHA3_SRC: &str = include_str!("../../../standard_library/core/sha3.velo");
const STD_CRYPTO_AEAD_SRC: &str = include_str!("../../../standard_library/core/aead.velo");
const STD_CRYPTO_PQC_SRC: &str = include_str!("../../../standard_library/core/pqc.velo");
const STD_CRYPTO_PQC_DSA_SRC: &str = include_str!("../../../standard_library/core/pqc_dsa.velo");
const STD_TESTING_SRC: &str = include_str!("../../../standard_library/core/testing.velo");

#[derive(Debug, Clone)]
struct ExportedSymbol {
    is_pub: bool,
    span: Span,
}

#[derive(Debug)]
struct LoadedModule {
    key: String,
    is_root: bool,
    program: ast::Program,
    exports: HashMap<String, ExportedSymbol>,
}

/// Loads the root module and all transitive `import`ed modules (`std::*`, local project
/// modules, and `velo.toml` path dependencies), verifying cycles (`E0205`) and strict
/// `pub` visibility (`E0206`), and links them into a single collision-free AST whose
/// spans preserve exact original `FileId`s in `source_map`.
pub fn load_and_link_program(
    root_name: &str,
    root_source: &str,
    root_file_path: Option<&Path>,
    source_map: &mut SourceMap,
    diags: &mut DiagnosticBag,
) -> (ast::Program, u32) {
    let root_file_id = source_map.add_file(root_name.to_string(), root_source.to_string());
    let root_src_copy = source_map.get(root_file_id).unwrap().source.clone();
    let tokens = lex(root_file_id, &root_src_copy, diags);
    let (root_program, mut next_node_id) = parse_with_base_id(&tokens, 1, diags);

    let has_imports = root_program
        .items
        .iter()
        .any(|it| matches!(it, ast::Item::Import(_)));
    if !has_imports {
        return (root_program, next_node_id);
    }

    // Discover project root (`velo.toml`), base `src/` directory, and local path dependencies
    let (project_src_dir, dep_roots) = discover_project_context(root_file_path);

    let mut loader = ModuleLoader {
        source_map,
        diags,
        next_node_id: &mut next_node_id,
        project_src_dir,
        dep_roots,
        modules: HashMap::new(),
        topo_order: Vec::new(),
        visiting: Vec::new(),
    };

    let root_key = "<root>".to_string();
    loader.visiting.push(root_key.clone());
    let root_imports = collect_imports(&root_program);
    let root_dir = root_file_path.and_then(|p| p.parent()).map(Path::to_path_buf);
    for imp in &root_imports {
        loader.load_import(imp, root_dir.as_deref());
    }
    loader.visiting.pop();

    let root_exports = collect_exports(&root_program);
    loader.modules.insert(
        root_key.clone(),
        LoadedModule {
            key: root_key.clone(),
            is_root: true,
            program: root_program,
            exports: root_exports,
        },
    );
    loader.topo_order.push(root_key);

    if loader.diags.has_errors() {
        return (ast::Program { items: Vec::new() }, next_node_id);
    }

    let linked = loader.link_all();
    (linked, next_node_id)
}

fn discover_project_context(
    root_file_path: Option<&Path>,
) -> (Option<PathBuf>, BTreeMap<String, PathBuf>) {
    let Some(entry_path) = root_file_path else {
        return (None, BTreeMap::new());
    };
    if let Some((proj_root, manifest)) = VeloManifest::find_project_root(entry_path) {
        let deps = manifest.resolve_local_dep_roots(&proj_root);
        let src_dir = proj_root.join("src");
        let base = if src_dir.is_dir() {
            src_dir
        } else {
            entry_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or(proj_root)
        };
        return (Some(base), deps);
    }
    (entry_path.parent().map(Path::to_path_buf), BTreeMap::new())
}

struct ModuleLoader<'a> {
    source_map: &'a mut SourceMap,
    diags: &'a mut DiagnosticBag,
    next_node_id: &'a mut u32,
    project_src_dir: Option<PathBuf>,
    dep_roots: BTreeMap<String, PathBuf>,
    modules: HashMap<String, LoadedModule>,
    topo_order: Vec<String>,
    visiting: Vec<String>,
}

impl<'a> ModuleLoader<'a> {
    fn load_import(&mut self, imp: &ast::ImportDecl, caller_dir: Option<&Path>) {
        let key = imp
            .path
            .iter()
            .map(|id| id.name.as_str())
            .collect::<Vec<_>>()
            .join("::");

        if let Some(pos) = self.visiting.iter().position(|k| k == &key) {
            let mut chain: Vec<String> = self.visiting[pos..].to_vec();
            chain.push(key);
            self.diags.push(Diagnostic::error(
                "E0205",
                format!("cyclic module import detected: {}", chain.join(" -> ")),
                imp.span,
            ));
            return;
        }

        if self.modules.contains_key(&key) {
            return;
        }

        let Some((display_name, source_text, mod_dir)) =
            self.resolve_module_source(&imp.path, caller_dir)
        else {
            self.diags.push(Diagnostic::error(
                "E0204",
                format!("cannot resolve module `{key}`"),
                imp.span,
            ));
            return;
        };

        let fid = self.source_map.add_file(display_name, source_text);
        let src_copy = self.source_map.get(fid).unwrap().source.clone();
        let tokens = lex(fid, &src_copy, self.diags);
        let (prog, next_id) = parse_with_base_id(&tokens, *self.next_node_id, self.diags);
        *self.next_node_id = next_id;

        self.visiting.push(key.clone());
        let nested_imports = collect_imports(&prog);
        for nested in &nested_imports {
            self.load_import(nested, mod_dir.as_deref());
        }
        self.visiting.pop();

        let exports = collect_exports(&prog);
        self.modules.insert(
            key.clone(),
            LoadedModule {
                key: key.clone(),
                is_root: false,
                program: prog,
                exports,
            },
        );
        self.topo_order.push(key);
    }

    fn resolve_module_source(
        &self,
        path: &[ast::Ident],
        caller_dir: Option<&Path>,
    ) -> Option<(String, String, Option<PathBuf>)> {
        let segs: Vec<&str> = path.iter().map(|s| s.name.as_str()).collect();
        if segs.is_empty() {
            return None;
        }

        // 1. Built-in `standard_library/core` (`std::math`, `std::finance`)
        if segs[0] == "std" {
            return match segs.as_slice() {
                ["std", "math"] => Some((
                    "standard_library/core/math.velo".to_string(),
                    STD_MATH_SRC.to_string(),
                    None,
                )),
                ["std", "time"] => Some((
                    "standard_library/core/time.velo".to_string(),
                    STD_TIME_SRC.to_string(),
                    None,
                )),
                ["std", "random"] => Some((
                    "standard_library/core/random.velo".to_string(),
                    STD_RANDOM_SRC.to_string(),
                    None,
                )),
                ["std", "finance"] => Some((
                    "standard_library/core/finance.velo".to_string(),
                    STD_FINANCE_SRC.to_string(),
                    None,
                )),
                ["std", "text"] => Some((
                    "standard_library/core/text.velo".to_string(),
                    STD_TEXT_SRC.to_string(),
                    None,
                )),
                ["std", "hash"] => Some((
                    "standard_library/core/hash.velo".to_string(),
                    STD_HASH_SRC.to_string(),
                    None,
                )),
                ["std", "fs"] => Some((
                    "standard_library/core/fs.velo".to_string(),
                    STD_FS_SRC.to_string(),
                    None,
                )),
                ["std", "io"] => Some((
                    "standard_library/core/io.velo".to_string(),
                    STD_IO_SRC.to_string(),
                    None,
                )),
                ["std", "env"] => Some((
                    "standard_library/core/env.velo".to_string(),
                    STD_ENV_SRC.to_string(),
                    None,
                )),
                ["std", "process"] => Some((
                    "standard_library/core/process.velo".to_string(),
                    STD_PROCESS_SRC.to_string(),
                    None,
                )),
                ["std", "crypto"] => Some((
                    "standard_library/core/crypto.velo".to_string(),
                    STD_CRYPTO_SRC.to_string(),
                    None,
                )),
                ["std", "sha3"] => Some((
                    "standard_library/core/sha3.velo".to_string(),
                    STD_SHA3_SRC.to_string(),
                    None,
                )),
                ["std", "crypto", "aead"] => Some((
                    "standard_library/core/aead.velo".to_string(),
                    STD_CRYPTO_AEAD_SRC.to_string(),
                    None,
                )),
                ["std", "crypto", "pqc"] => Some((
                    "standard_library/core/pqc.velo".to_string(),
                    STD_CRYPTO_PQC_SRC.to_string(),
                    None,
                )),
                ["std", "crypto", "pqc_dsa"] => Some((
                    "standard_library/core/pqc_dsa.velo".to_string(),
                    STD_CRYPTO_PQC_DSA_SRC.to_string(),
                    None,
                )),
                ["std", "testing"] => Some((
                    "standard_library/core/testing.velo".to_string(),
                    STD_TESTING_SRC.to_string(),
                    None,
                )),
                _ => None,
            };
        }

        // 2. Local `velo.toml` path dependencies (`dep_name` or `dep_name::sub::mod`)
        if let Some(dep_root) = self.dep_roots.get(segs[0]) {
            if segs.len() == 1 {
                let entry_rel = VeloManifest::from_file(&dep_root.join("velo.toml"))
                    .map(|m| m.entry)
                    .unwrap_or_else(|_| "src/lib.velo".to_string());
                for candidate in [
                    dep_root.join(&entry_rel),
                    dep_root.join("src/lib.velo"),
                    dep_root.join("src/main.velo"),
                ] {
                    if candidate.is_file()
                        && let Ok(text) = fs::read_to_string(&candidate)
                    {
                        let dir = candidate.parent().map(Path::to_path_buf);
                        return Some((candidate.display().to_string(), text, dir));
                    }
                }
            } else {
                let dep_src = dep_root.join("src");
                if let Some(found) = lookup_rel_module(&dep_src, &segs[1..]) {
                    return Some(found);
                }
            }
            return None;
        }

        // 3. Local project modules relative to caller directory or project `src/`
        if let Some(cdir) = caller_dir
            && let Some(found) = lookup_rel_module(cdir, &segs)
        {
            return Some(found);
        }
        if let Some(sdir) = &self.project_src_dir
            && let Some(found) = lookup_rel_module(sdir, &segs)
        {
            return Some(found);
        }
        None
    }

    fn link_all(mut self) -> ast::Program {
        // Snapshot export tables across all loaded modules for visibility validation
        let all_exports: HashMap<String, HashMap<String, ExportedSymbol>> = self
            .modules
            .iter()
            .map(|(k, m)| (k.clone(), m.exports.clone()))
            .collect();

        let order = self.topo_order.clone();
        let mut linked_items = Vec::new();

        for mod_key in order {
            let Some(loaded) = self.modules.remove(&mod_key) else {
                continue;
            };
            let is_root = loaded.is_root;
            let mut imported_symbols: HashMap<String, String> = HashMap::new();
            let mut module_aliases: HashMap<String, String> = HashMap::new();

            // Validate imports and strict `pub` visibility (`E0201` / `E0206`)
            for item in &loaded.program.items {
                if let ast::Item::Import(imp) = item {
                    let target_key = imp
                        .path
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join("::");
                    let Some(target_exports) = all_exports.get(&target_key) else {
                        continue;
                    };
                    match &imp.spec {
                        ast::ImportSpec::Symbols(syms) => {
                            for sym in syms {
                                match target_exports.get(&sym.name) {
                                    Some(exp) if exp.is_pub => {
                                        imported_symbols.insert(
                                            sym.name.clone(),
                                            mangle_symbol(&target_key, false, &sym.name),
                                        );
                                    }
                                    Some(exp) => {
                                        self.diags.push(
                                            Diagnostic::error(
                                                "E0206",
                                                format!(
                                                    "symbol `{}` in module `{target_key}` is private",
                                                    sym.name
                                                ),
                                                sym.span,
                                            )
                                            .with_label(exp.span, "defined privately here")
                                            .with_help(format!(
                                                "mark `{}` as `pub` in module `{target_key}`",
                                                sym.name
                                            )),
                                        );
                                    }
                                    None => {
                                        self.diags.push(Diagnostic::error(
                                            "E0201",
                                            format!(
                                                "symbol `{}` not found in module `{target_key}`",
                                                sym.name
                                            ),
                                            sym.span,
                                        ));
                                    }
                                }
                            }
                        }
                        ast::ImportSpec::Module { alias } => {
                            let alias_name = alias
                                .as_ref()
                                .map(|a| a.name.clone())
                                .unwrap_or_else(|| imp.path.last().unwrap().name.clone());
                            module_aliases.insert(alias_name, target_key);
                        }
                    }
                }
            }

            let own_items: HashSet<String> = loaded.exports.keys().cloned().collect();
            let mut rewriter = ModuleRewriter {
                mod_key: &loaded.key,
                is_root,
                own_items: &own_items,
                imported_symbols: &imported_symbols,
                module_aliases: &module_aliases,
                all_exports: &all_exports,
                diags: self.diags,
                shadows: Vec::new(),
            };

            for item in loaded.program.items {
                if matches!(item, ast::Item::Import(_)) {
                    continue;
                }
                linked_items.push(rewriter.rewrite_item(item));
            }
        }

        ast::Program {
            items: linked_items,
        }
    }
}

fn lookup_rel_module(base: &Path, segs: &[&str]) -> Option<(String, String, Option<PathBuf>)> {
    let mut direct = base.to_path_buf();
    for &s in segs {
        direct.push(s);
    }
    let file_path = direct.with_extension("velo");
    if file_path.is_file()
        && let Ok(text) = fs::read_to_string(&file_path)
    {
        return Some((
            file_path.display().to_string(),
            text,
            file_path.parent().map(Path::to_path_buf),
        ));
    }
    let mod_file = direct.join("mod.velo");
    if mod_file.is_file()
        && let Ok(text) = fs::read_to_string(&mod_file)
    {
        return Some((
            mod_file.display().to_string(),
            text,
            mod_file.parent().map(Path::to_path_buf),
        ));
    }
    None
}

fn collect_imports(prog: &ast::Program) -> Vec<ast::ImportDecl> {
    prog.items
        .iter()
        .filter_map(|it| match it {
            ast::Item::Import(imp) => Some(imp.clone()),
            _ => None,
        })
        .collect()
}

fn collect_exports(prog: &ast::Program) -> HashMap<String, ExportedSymbol> {
    let mut out = HashMap::new();
    for item in &prog.items {
        match item {
            ast::Item::Function(f) => {
                out.insert(
                    f.name.name.clone(),
                    ExportedSymbol {
                        is_pub: f.is_pub,
                        span: f.name.span,
                    },
                );
            }
            ast::Item::ExternBlock(blk) => {
                for ef in &blk.functions {
                    out.insert(
                        ef.name.name.clone(),
                        ExportedSymbol {
                            is_pub: ef.is_pub,
                            span: ef.name.span,
                        },
                    );
                }
            }
            ast::Item::Struct(s) => {
                out.insert(
                    s.name.name.clone(),
                    ExportedSymbol {
                        is_pub: s.is_pub,
                        span: s.name.span,
                    },
                );
            }
            ast::Item::Enum(e) => {
                out.insert(
                    e.name.name.clone(),
                    ExportedSymbol {
                        is_pub: e.is_pub,
                        span: e.name.span,
                    },
                );
            }
            ast::Item::Trait(tr) => {
                out.insert(
                    tr.name.name.clone(),
                    ExportedSymbol {
                        is_pub: tr.is_pub,
                        span: tr.name.span,
                    },
                );
            }
            ast::Item::Const(c) => {
                out.insert(
                    c.name.name.clone(),
                    ExportedSymbol {
                        is_pub: c.is_pub,
                        span: c.name.span,
                    },
                );
            }
            ast::Item::TypeAlias(t) => {
                out.insert(
                    t.name.name.clone(),
                    ExportedSymbol {
                        is_pub: t.is_pub,
                        span: t.name.span,
                    },
                );
            }
            ast::Item::Import(_) | ast::Item::Impl(_) => {}
        }
    }
    out
}

fn mangle_symbol(mod_key: &str, is_root: bool, name: &str) -> String {
    if is_root {
        name.to_string()
    } else {
        format!("__m_{}__{name}", mod_key.replace("::", "__"))
    }
}

struct ModuleRewriter<'a> {
    mod_key: &'a str,
    is_root: bool,
    own_items: &'a HashSet<String>,
    imported_symbols: &'a HashMap<String, String>,
    module_aliases: &'a HashMap<String, String>,
    all_exports: &'a HashMap<String, HashMap<String, ExportedSymbol>>,
    diags: &'a mut DiagnosticBag,
    shadows: Vec<HashSet<String>>,
}

impl<'a> ModuleRewriter<'a> {
    fn is_shadowed(&self, name: &str) -> bool {
        self.shadows.iter().any(|s| s.contains(name))
    }

    fn resolve_single_name(&self, name: &str) -> Option<String> {
        if let Some(mangled) = self.imported_symbols.get(name) {
            return Some(mangled.clone());
        }
        if self.own_items.contains(name) {
            return Some(mangle_symbol(self.mod_key, self.is_root, name));
        }
        None
    }

    fn resolve_qualified_member(&mut self, alias: &str, member: &ast::Ident) -> Option<String> {
        let target_key = self.module_aliases.get(alias)?;
        let exports = self.all_exports.get(target_key)?;
        match exports.get(&member.name) {
            Some(exp) if exp.is_pub => Some(mangle_symbol(target_key, false, &member.name)),
            Some(exp) => {
                self.diags.push(
                    Diagnostic::error(
                        "E0206",
                        format!(
                            "symbol `{}` in module `{target_key}` is private",
                            member.name
                        ),
                        member.span,
                    )
                    .with_label(exp.span, "defined privately here")
                    .with_help(format!(
                        "mark `{}` as `pub` in module `{target_key}`",
                        member.name
                    )),
                );
                Some(mangle_symbol(target_key, false, &member.name))
            }
            None => {
                self.diags.push(Diagnostic::error(
                    "E0201",
                    format!(
                        "symbol `{}` not found in module `{target_key}`",
                        member.name
                    ),
                    member.span,
                ));
                None
            }
        }
    }

    fn rewrite_item(&mut self, item: ast::Item) -> ast::Item {
        match item {
            ast::Item::Function(mut f) => {
                if f.extern_abi.is_some() && f.link_name.is_none() {
                    f.link_name = Some(f.name.name.clone());
                }
                f.name.name = mangle_symbol(self.mod_key, self.is_root, &f.name.name);
                if !self.is_root {
                    // Only root module `pub fn`s are exported in WASM binary interface
                    f.is_pub = false;
                }
                ast::Item::Function(self.rewrite_function(f))
            }
            ast::Item::ExternBlock(mut blk) => {
                for ef in &mut blk.functions {
                    if ef.link_name.is_none() {
                        ef.link_name = Some(ef.name.name.clone());
                    }
                    ef.name.name = mangle_symbol(self.mod_key, self.is_root, &ef.name.name);
                    if !self.is_root {
                        ef.is_pub = false;
                    }
                    for p in &mut ef.params {
                        p.ty = self.rewrite_type_expr(p.ty.clone());
                    }
                    ef.return_type = ef.return_type.take().map(|t| self.rewrite_type_expr(t));
                }
                ast::Item::ExternBlock(blk)
            }
            ast::Item::Struct(mut s) => {
                s.name.name = mangle_symbol(self.mod_key, self.is_root, &s.name.name);
                self.shadows.push(HashSet::new());
                for tp in &mut s.type_params {
                    self.shadows.last_mut().unwrap().insert(tp.name.name.clone());
                    for b in &mut tp.bounds {
                        if let Some(m) = self.resolve_single_name(&b.name) {
                            b.name = m;
                        }
                    }
                }
                for field in &mut s.fields {
                    field.ty = self.rewrite_type_expr(field.ty.clone());
                }
                self.shadows.pop();
                ast::Item::Struct(s)
            }
            ast::Item::Enum(mut e) => {
                e.name.name = mangle_symbol(self.mod_key, self.is_root, &e.name.name);
                self.shadows.push(HashSet::new());
                for tp in &mut e.type_params {
                    self.shadows.last_mut().unwrap().insert(tp.name.name.clone());
                    for b in &mut tp.bounds {
                        if let Some(m) = self.resolve_single_name(&b.name) {
                            b.name = m;
                        }
                    }
                }
                for v in &mut e.variants {
                    v.fields = v
                        .fields
                        .drain(..)
                        .map(|t| self.rewrite_type_expr(t))
                        .collect();
                }
                self.shadows.pop();
                ast::Item::Enum(e)
            }
            ast::Item::Trait(mut tr) => {
                tr.name.name = mangle_symbol(self.mod_key, self.is_root, &tr.name.name);
                self.shadows.push(HashSet::new());
                for tp in &mut tr.type_params {
                    self.shadows.last_mut().unwrap().insert(tp.name.name.clone());
                }
                for m in &mut tr.methods {
                    for p in &mut m.params {
                        p.ty = self.rewrite_type_expr(p.ty.clone());
                    }
                    m.return_type = m.return_type.take().map(|t| self.rewrite_type_expr(t));
                }
                self.shadows.pop();
                ast::Item::Trait(tr)
            }
            ast::Item::Impl(mut imp) => {
                self.shadows.push(HashSet::new());
                for tp in &mut imp.type_params {
                    self.shadows.last_mut().unwrap().insert(tp.name.name.clone());
                    for b in &mut tp.bounds {
                        if let Some(m) = self.resolve_single_name(&b.name) {
                            b.name = m;
                        }
                    }
                }
                if let Some(tr_name) = &mut imp.trait_name
                    && let Some(m) = self.resolve_single_name(&tr_name.name)
                {
                    tr_name.name = m;
                }
                if let Some(m) = self.resolve_single_name(&imp.target.name) {
                    imp.target.name = m;
                }
                imp.target_type_args = imp
                    .target_type_args
                    .into_iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => ast::TypeArg::Type(self.rewrite_type_expr(t)),
                        other => other,
                    })
                    .collect();
                imp.methods = imp
                    .methods
                    .into_iter()
                    .map(|m| self.rewrite_function(m))
                    .collect();
                self.shadows.pop();
                ast::Item::Impl(imp)
            }
            ast::Item::Const(mut c) => {
                c.name.name = mangle_symbol(self.mod_key, self.is_root, &c.name.name);
                c.ty = self.rewrite_type_expr(c.ty);
                c.value = self.rewrite_expr(c.value);
                ast::Item::Const(c)
            }
            ast::Item::TypeAlias(mut t) => {
                t.name.name = mangle_symbol(self.mod_key, self.is_root, &t.name.name);
                t.target = self.rewrite_type_expr(t.target);
                ast::Item::TypeAlias(t)
            }
            ast::Item::Import(i) => ast::Item::Import(i),
        }
    }

    fn rewrite_function(&mut self, mut f: ast::FunctionDecl) -> ast::FunctionDecl {
        self.shadows.push(HashSet::new());
        for tp in &mut f.type_params {
            self.shadows.last_mut().unwrap().insert(tp.name.name.clone());
            for b in &mut tp.bounds {
                if let Some(m) = self.resolve_single_name(&b.name) {
                    b.name = m;
                }
            }
        }
        for p in &mut f.params {
            p.ty = self.rewrite_type_expr(p.ty.clone());
            self.shadows.last_mut().unwrap().insert(p.name.name.clone());
        }
        f.return_type = f.return_type.map(|t| self.rewrite_type_expr(t));
        f.body = self.rewrite_block(f.body);
        self.shadows.pop();
        f
    }

    fn rewrite_type_expr(&mut self, mut te: ast::TypeExpr) -> ast::TypeExpr {
        te.kind = match te.kind {
            ast::TypeExprKind::Reference { mutable, inner } => ast::TypeExprKind::Reference {
                mutable,
                inner: Box::new(self.rewrite_type_expr(*inner)),
            },
            ast::TypeExprKind::Slice(elem) => {
                ast::TypeExprKind::Slice(Box::new(self.rewrite_type_expr(*elem)))
            }
            ast::TypeExprKind::MutSlice(elem) => {
                ast::TypeExprKind::MutSlice(Box::new(self.rewrite_type_expr(*elem)))
            }
            ast::TypeExprKind::RawPtr { mutable, inner } => ast::TypeExprKind::RawPtr {
                mutable,
                inner: Box::new(self.rewrite_type_expr(*inner)),
            },
            ast::TypeExprKind::Fn {
                params,
                return_type,
            } => ast::TypeExprKind::Fn {
                params: params
                    .into_iter()
                    .map(|p| self.rewrite_type_expr(p))
                    .collect(),
                return_type: Box::new(self.rewrite_type_expr(*return_type)),
            },
            ast::TypeExprKind::Tuple(elems) => ast::TypeExprKind::Tuple(
                elems
                    .into_iter()
                    .map(|e| self.rewrite_type_expr(e))
                    .collect(),
            ),
            ast::TypeExprKind::Named { mut path, args } => {
                let new_args = args
                    .into_iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => ast::TypeArg::Type(self.rewrite_type_expr(t)),
                        ast::TypeArg::IntConst(v, sp) => ast::TypeArg::IntConst(v, sp),
                    })
                    .collect();
                if path.len() == 2 && self.module_aliases.contains_key(&path[0].name) {
                    if let Some(mangled) = self.resolve_qualified_member(&path[0].name, &path[1]) {
                        let span = path[0].span.merge(path[1].span);
                        path = vec![ast::Ident {
                            name: mangled,
                            span,
                        }];
                    }
                } else if path.len() == 1
                    && let Some(mangled) = self.resolve_single_name(&path[0].name)
                {
                    path[0].name = mangled;
                }
                ast::TypeExprKind::Named {
                    path,
                    args: new_args,
                }
            }
        };
        te
    }

    fn rewrite_block(&mut self, mut block: ast::Block) -> ast::Block {
        self.shadows.push(HashSet::new());
        block.stmts = block
            .stmts
            .into_iter()
            .map(|s| self.rewrite_stmt(s))
            .collect();
        block.tail = block.tail.map(|e| Box::new(self.rewrite_expr(*e)));
        self.shadows.pop();
        block
    }

    fn rewrite_stmt(&mut self, mut stmt: ast::Stmt) -> ast::Stmt {
        stmt.kind = match stmt.kind {
            ast::StmtKind::Let {
                mutable,
                name,
                ty,
                init,
            } => {
                let init = self.rewrite_expr(init);
                let ty = ty.map(|t| self.rewrite_type_expr(t));
                if let Some(id) = &name {
                    self.shadows.last_mut().unwrap().insert(id.name.clone());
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
                        index: Box::new(self.rewrite_expr(*index)),
                    },
                    other => other,
                };
                ast::StmtKind::Assign {
                    target,
                    value: self.rewrite_expr(value),
                }
            }
            ast::StmtKind::Return(e) => ast::StmtKind::Return(e.map(|x| self.rewrite_expr(x))),
            ast::StmtKind::Discard(e) => ast::StmtKind::Discard(self.rewrite_expr(e)),
            ast::StmtKind::Assert { cond, message } => ast::StmtKind::Assert {
                cond: self.rewrite_expr(cond),
                message: message.map(|m| self.rewrite_expr(m)),
            },
            ast::StmtKind::While { cond, body } => ast::StmtKind::While {
                cond: self.rewrite_expr(cond),
                body: self.rewrite_block(body),
            },
            ast::StmtKind::For { var, iter, body } => {
                let iter = match iter {
                    ast::ForIter::Range { start, end } => ast::ForIter::Range {
                        start: self.rewrite_expr(start),
                        end: self.rewrite_expr(end),
                    },
                    ast::ForIter::Collection(col) => {
                        ast::ForIter::Collection(self.rewrite_expr(col))
                    }
                };
                self.shadows.push(HashSet::new());
                self.shadows.last_mut().unwrap().insert(var.name.clone());
                let body = self.rewrite_block(body);
                self.shadows.pop();
                ast::StmtKind::For { var, iter, body }
            }
            ast::StmtKind::Break => ast::StmtKind::Break,
            ast::StmtKind::Continue => ast::StmtKind::Continue,
            ast::StmtKind::Expr(e) => ast::StmtKind::Expr(self.rewrite_expr(e)),
        };
        stmt
    }

    fn rewrite_expr(&mut self, mut expr: ast::Expr) -> ast::Expr {
        expr.kind = match expr.kind {
            ast::ExprKind::Literal(l) => ast::ExprKind::Literal(l),
            ast::ExprKind::Error => ast::ExprKind::Error,
            ast::ExprKind::Path {
                mut segments,
                type_args,
            } => {
                let new_args = type_args
                    .into_iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => ast::TypeArg::Type(self.rewrite_type_expr(t)),
                        ast::TypeArg::IntConst(v, sp) => ast::TypeArg::IntConst(v, sp),
                    })
                    .collect();

                if segments.len() == 1 {
                    if !self.is_shadowed(&segments[0].name)
                        && let Some(mangled) = self.resolve_single_name(&segments[0].name)
                    {
                        segments[0].name = mangled;
                    }
                } else if segments.len() == 2 {
                    if !self.is_shadowed(&segments[0].name)
                        && self.module_aliases.contains_key(&segments[0].name)
                    {
                        if let Some(mangled) =
                            self.resolve_qualified_member(&segments[0].name, &segments[1])
                        {
                            let span = segments[0].span.merge(segments[1].span);
                            segments = vec![ast::Ident {
                                name: mangled,
                                span,
                            }];
                        }
                    } else if !self.is_shadowed(&segments[0].name)
                        && let Some(mangled) = self.resolve_single_name(&segments[0].name)
                    {
                        segments[0].name = mangled;
                    }
                } else if segments.len() == 3
                    && !self.is_shadowed(&segments[0].name)
                    && self.module_aliases.contains_key(&segments[0].name)
                    && let Some(mangled) =
                        self.resolve_qualified_member(&segments[0].name, &segments[1])
                {
                    let span = segments[0].span.merge(segments[1].span);
                    let member = segments.pop().unwrap();
                    segments = vec![
                        ast::Ident {
                            name: mangled,
                            span,
                        },
                        member,
                    ];
                }
                ast::ExprKind::Path {
                    segments,
                    type_args: new_args,
                }
            }
            ast::ExprKind::Unary { op, operand } => ast::ExprKind::Unary {
                op,
                operand: Box::new(self.rewrite_expr(*operand)),
            },
            ast::ExprKind::Binary { op, lhs, rhs } => ast::ExprKind::Binary {
                op,
                lhs: Box::new(self.rewrite_expr(*lhs)),
                rhs: Box::new(self.rewrite_expr(*rhs)),
            },
            ast::ExprKind::Call { callee, args } => ast::ExprKind::Call {
                callee: Box::new(self.rewrite_expr(*callee)),
                args: args.into_iter().map(|a| self.rewrite_expr(a)).collect(),
            },
            ast::ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => ast::ExprKind::MethodCall {
                receiver: Box::new(self.rewrite_expr(*receiver)),
                method,
                args: args.into_iter().map(|a| self.rewrite_expr(a)).collect(),
            },
            ast::ExprKind::Field { receiver, field } => ast::ExprKind::Field {
                receiver: Box::new(self.rewrite_expr(*receiver)),
                field,
            },
            ast::ExprKind::TupleIndex {
                receiver,
                index,
                index_span,
            } => ast::ExprKind::TupleIndex {
                receiver: Box::new(self.rewrite_expr(*receiver)),
                index,
                index_span,
            },
            ast::ExprKind::StructLiteral {
                mut name,
                type_args,
                fields,
            } => {
                if let Some(mangled) = self.resolve_single_name(&name.name) {
                    name.name = mangled;
                }
                let type_args = type_args
                    .into_iter()
                    .map(|a| match a {
                        ast::TypeArg::Type(t) => ast::TypeArg::Type(self.rewrite_type_expr(t)),
                        other => other,
                    })
                    .collect();
                let fields = fields
                    .into_iter()
                    .map(|mut f| {
                        f.value = self.rewrite_expr(f.value);
                        f
                    })
                    .collect();
                ast::ExprKind::StructLiteral {
                    name,
                    type_args,
                    fields,
                }
            }
            ast::ExprKind::Tuple(elems) => {
                ast::ExprKind::Tuple(elems.into_iter().map(|e| self.rewrite_expr(e)).collect())
            }
            ast::ExprKind::ArrayLiteral(elems) => ast::ExprKind::ArrayLiteral(
                elems.into_iter().map(|e| self.rewrite_expr(e)).collect(),
            ),
            ast::ExprKind::Index { receiver, index } => ast::ExprKind::Index {
                receiver: Box::new(self.rewrite_expr(*receiver)),
                index: Box::new(self.rewrite_expr(*index)),
            },
            ast::ExprKind::Slice {
                receiver,
                start,
                end,
            } => ast::ExprKind::Slice {
                receiver: Box::new(self.rewrite_expr(*receiver)),
                start: Box::new(self.rewrite_expr(*start)),
                end: Box::new(self.rewrite_expr(*end)),
            },
            ast::ExprKind::Closure {
                mut params,
                return_type,
                body,
            } => {
                self.shadows.push(HashSet::new());
                for p in &mut params {
                    p.ty = p.ty.take().map(|t| self.rewrite_type_expr(t));
                    self.shadows.last_mut().unwrap().insert(p.name.name.clone());
                }
                let return_type = return_type.map(|t| self.rewrite_type_expr(t));
                let body = Box::new(self.rewrite_expr(*body));
                self.shadows.pop();
                ast::ExprKind::Closure {
                    params,
                    return_type,
                    body,
                }
            }
            ast::ExprKind::Cast { expr: inner, target } => ast::ExprKind::Cast {
                expr: Box::new(self.rewrite_expr(*inner)),
                target: self.rewrite_type_expr(target),
            },
            ast::ExprKind::Try(inner) => ast::ExprKind::Try(Box::new(self.rewrite_expr(*inner))),
            ast::ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => ast::ExprKind::If {
                cond: Box::new(self.rewrite_expr(*cond)),
                then_branch: self.rewrite_block(then_branch),
                else_branch: else_branch.map(|eb| Box::new(self.rewrite_expr(*eb))),
            },
            ast::ExprKind::Match { scrutinee, arms } => {
                let scrutinee = Box::new(self.rewrite_expr(*scrutinee));
                let arms = arms
                    .into_iter()
                    .map(|mut arm| {
                        self.shadows.push(HashSet::new());
                        arm.pattern = self.rewrite_pattern(arm.pattern);
                        arm.body = self.rewrite_expr(arm.body);
                        self.shadows.pop();
                        arm
                    })
                    .collect();
                ast::ExprKind::Match { scrutinee, arms }
            }
            ast::ExprKind::Block(b) => ast::ExprKind::Block(self.rewrite_block(b)),
            ast::ExprKind::UnsafeBlock(b) => ast::ExprKind::UnsafeBlock(self.rewrite_block(b)),
        };
        expr
    }

    fn rewrite_pattern(&mut self, mut pat: ast::Pattern) -> ast::Pattern {
        match &mut pat.kind {
            ast::PatternKind::Some(b)
            | ast::PatternKind::Ok(b)
            | ast::PatternKind::Err(b)
            | ast::PatternKind::Binding(b) => {
                if let Some(id) = &b.name {
                    self.shadows.last_mut().unwrap().insert(id.name.clone());
                }
            }
            ast::PatternKind::Variant {
                module_alias,
                enum_name,
                bindings,
                ..
            } => {
                if let Some(alias) = module_alias.take() {
                    if let Some(mangled) = self.resolve_qualified_member(&alias.name, enum_name) {
                        enum_name.name = mangled;
                    }
                } else if let Some(mangled) = self.resolve_single_name(&enum_name.name) {
                    enum_name.name = mangled;
                }
                for b in bindings {
                    if let Some(id) = &b.name {
                        self.shadows.last_mut().unwrap().insert(id.name.clone());
                    }
                }
            }
            _ => {}
        }
        pat
    }
}
