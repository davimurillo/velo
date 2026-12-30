<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="180" />
</p>

# Editor & IDE Integration (`velo lsp`)

> 🌐 **Language / Idioma:** **English** | [Español (`README.es.md`)](README.es.md)

VELO ships with a built-in, zero-dependency **Language Server Protocol (LSP 3.17)** server (`velo lsp`) backed directly by the real VELO compiler frontend (`velo-driver` + `velo-fmt`).

### Supported Capabilities (`VELO-SPEC-029`)
- **Live Diagnostics:** Real-time lexer, parser, decimal precision (`E0305`), currency mismatch (`E0306`), CFG/NLL ownership (`E0401`–`E0404`), and Default-Deny effect (`E0501`–`E0503`) diagnostics as you type.
- **Hover (`textDocument/hover`):** Inferred types, function signatures with `effects [...]`, struct fields, enum variants, and `///` doc comments.
- **Go to Definition (`textDocument/definition`):** Jump to local symbols and imported modules.
- **Completions (`textDocument/completion`):** Context-aware suggestions for `RoundingMode::*`, `std::*` / `std::crypto::*` modules, methods after `.`, local symbols, core types, and keywords.
- **Canonical Formatting (`textDocument/formatting`):** Powered directly by `velo fmt`.
- **Document Outline (`textDocument/documentSymbol`):** Hierarchical outline of functions, structs/fields, enums/variants, traits, `impl` blocks, and constants.

---

## Neovim (`nvim` 0.11+ native `vim.lsp.config`)

```lua
vim.filetype.add({ extension = { velo = "velo" } })

vim.lsp.config("velo", {
  cmd = { "velo", "lsp" },
  filetypes = { "velo" },
  root_markers = { "velo.toml", ".git" },
})
vim.lsp.enable("velo")
```

---

## Helix (`~/.config/helix/languages.toml`)

```toml
[[language]]
name = "velo"
scope = "source.velo"
file-types = ["velo"]
roots = ["velo.toml", ".git"]
comment-token = "//"
language-servers = ["velo-lsp"]
auto-format = true

[language-server.velo-lsp]
command = "velo"
args = ["lsp"]
```

---

## Zed (`~/.config/zed/settings.json`)

```json
{
  "lsp": {
    "velo-lsp": {
      "binary": {
        "path": "velo",
        "arguments": ["lsp"]
      }
    }
  }
}
```

---

## VS Code (Generic LSP Client / Extension)

Configure any generic LSP client extension (or a custom VS Code extension) to launch:

```json
{
  "command": "velo",
  "args": ["lsp"],
  "languages": ["velo"],
  "filePatterns": ["**/*.velo"]
}
```

Make sure `velo` (`target/release/velo` or installed binary) is on your `PATH`.
