<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="180" />
</p>

# Integración con Editores e IDEs (`velo lsp`)

> 🌐 **Idioma / Language:** [English (`README.md`)](README.md) | **Español**

VELO incluye de serie un servidor oficial del protocolo **Language Server Protocol (LSP 3.17)** con cero dependencias externas (`velo lsp`), respaldado directamente por el frontend real del compilador (`velo-driver` + `velo-fmt`).

### Capacidades Soportadas (`VELO-SPEC-029`)
- **Diagnósticos en vivo:** errores de sintaxis, precisión decimal (`E0305`), divisas (`E0306`), Ownership/NLL (`E0401`–`E0404`) y efectos *Default Deny* (`E0501`–`E0503`) mientras escribes.
- **Hover (`textDocument/hover`):** tipos inferidos, firmas de funciones con `effects [...]`, campos de structs, variantes de enums y documentación `///`.
- **Ir a Definición (`textDocument/definition`):** salto directo a símbolos locales y módulos importados.
- **Autocompletado (`textDocument/completion`):** sugerencias contextuales tras `RoundingMode::`, `std::`, `std::crypto::` y `.`, además de símbolos locales, tipos núcleo y palabras clave.
- **Formateo Canónico (`textDocument/formatting`):** integrado directamente con `velo fmt`.
- **Esquema de Documento (`textDocument/documentSymbol`):** vista jerárquica de funciones, structs/campos, enums/variantes, traits, bloques `impl` y constantes.

---

## Neovim (`nvim` 0.11+ `vim.lsp.config` nativo)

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

## VS Code (Cliente LSP Genérico / Extensión)

Configura cualquier extensión cliente LSP (o una extensión propia de VS Code) apuntando al comando:

```json
{
  "command": "velo",
  "args": ["lsp"],
  "languages": ["velo"],
  "filePatterns": ["**/*.velo"]
}
```

Asegúrate de que el binario `velo` (`target/release/velo` o instalado) esté en tu variable `PATH`.
