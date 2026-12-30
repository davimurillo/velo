# VELO-SPEC-029: Política de Seguridad Raíz (`SECURITY.md`) y Servidor Oficial de Lenguaje `velo lsp` (LSP 3.17 Cero Dependencias)

- **ID:** `VELO-SPEC-029`
- **Versión:** `0.6.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-006`, `VELO-SPEC-008`, `VELO-SPEC-009`, `VELO-SPEC-012`, `VELO-SPEC-019`

## 1. Propósito

Dotar a VELO de:
1. **Transparencia formal de seguridad (`SECURITY.md` y `SECURITY.es.md`)** documentando el modelo de amenazas, garantías verificadas, límites explícitos (auditoría FIPS 140-3, fronteras `unsafe`/`ffi.unsafe`, HashDoS) y proceso de divulgación privada.
2. **Servidor oficial del protocolo Language Server Protocol (`velo lsp`, LSP 3.17 sobre `stdio`)** implementado **100% con cero crates Rust externos** (parser/serializador JSON-RPC 2.0 propio con tramado `Content-Length` + `unsafe_code = "forbid"`), reutilizando directamente el pipeline real de `velo-driver` sin duplicar el lexer, parser, resolver, typechecker, borrow checker ni analizador de efectos.

## 2. Arquitectura del Servidor `velo lsp`

### 2.1 Entrada de Driver Compartida (`velo_driver::analyze_source_with_path`)
- Expone `AnalysisSnapshot` en `compiler/driver/src/lib.rs`:
  - `source_map: SourceMap`
  - `diagnostics: DiagnosticBag`
  - `root_program: velo_ast::Program` (AST del documento abierto para símbolos y `///` docstrings)
  - `linked_program: Option<velo_ast::Program>`
  - `resolution: Option<velo_resolve::Resolution>`
  - `checked: Option<velo_semantic::CheckedProgram>`
- **Invariante de seguridad:** `velo lsp` ejecuta únicamente análisis estático; jamás compila a ejecutable ni invoca código de usuario.
- **Resolución de proyecto:** detecta automáticamente `velo.toml` cercano al URI del archivo abierto para aplicar el perfil (`easy`/`pro`/`systems`) y resolver `import` locales y `std::*`.

### 2.2 Capacidades LSP 3.17 Soportadas (`stdio`, JSON-RPC 2.0)
- **Ciclo de vida:** `initialize`, `initialized`, `shutdown`, `exit`.
- **Sincronización de documentos:** `textDocument/didOpen`, `textDocument/didChange` (Full sync), `textDocument/didSave`, `textDocument/didClose` (limpia diagnósticos).
- **Diagnósticos en vivo (`textDocument/publishDiagnostics`):**
  - Publica diagnósticos exactos del archivo abierto (filtrando `FileId == 0`) con `range` 0-indexed (`line`/`character`), `severity` (`1 = Error`, `2 = Warning`, `3 = Info`), `code` (`E0xxx`/`W0xxx`), `source: "velo"` y `message` (incluyendo `help` si existe).
- **`textDocument/hover`:**
  - Resuelve el símbolo/expresión exacto bajo el cursor a partir de `resolution` + `checked` + `root_program`, devolviendo Markdown con firma de función (`fn (...) -> R effects [...]`), tipo inferido de variables/parámetros, campos de `struct`, variantes de `enum`, y comentarios `///` adjuntos.
- **`textDocument/definition`:**
  - Salto a definición de símbolos locales (`let`, parámetros, `fn`, `struct`, `enum`, `trait`, `const`, `type`) e ítems importados de módulos locales o `standard_library/core/*.velo` (cuando existen en el workspace).
- **`textDocument/completion`:**
  - Sugiere palabras clave del núcleo, tipos primitivos/financieros (`Decimal`, `Money`, `RoundingMode`, `Bytes`, `Arena`, `Box`, `Vec`, `HashMap`, `HashSet`, `Option`, `Result`), todos los 13 módulos `std::*`, símbolos locales/top-level y completado contextual tras `.` o `::` (métodos conocidos, variantes `RoundingMode::*`, módulos `std::*`).
- **`textDocument/formatting`:**
  - Invoca directamente `velo_fmt::format_source` sobre el documento en memoria y devuelve un `TextEdit` exacto si el formato canónico difiere (cero duplicación de lógica).
- **`textDocument/documentSymbol`:**
  - Devuelve el esquema jerárquico del archivo (`Function`, `Struct`, `Enum`, `Interface`/`Trait`, `Constant`, `TypeParameter`/alias y métodos `impl`).

### 2.3 Guías de Editores (`editors/`)
- `editors/README.md` y `editors/README.es.md`: configuración lista para copiar/pegar en **VS Code**, **Neovim (`nvim-lspconfig` / `vim.lsp.config`)**, **Zed** y **Helix**.

## 3. Criterios de Aceptación (`AT-33a..d`)

- `AT-33a`: Arranque real del proceso `velo lsp` por `stdin`/`stdout` (tramado `Content-Length`), handshake `initialize` + `initialized`, `didOpen` sobre archivo válido (`0` diagnósticos) → `didChange` introduciendo error de tipo/efecto (`E0305`/`E0501`) verificando `publishDiagnostics` con código/línea/columna exactos → `didChange` reparando el error (`0` diagnósticos) → `shutdown` + `exit` (código `0`).
- `AT-33b`: `textDocument/hover` (tipo inferido de variable `Decimal`, firma de función con `effects [...]` y docstring `///`), `textDocument/definition` (salto exacto a declaración de función/struct/variable), y `textDocument/documentSymbol` (lista completa de funciones/structs/enums/métodos).
- `AT-33c`: `textDocument/completion` (tipos núcleo, `std::*`, símbolos locales, variantes `RoundingMode::HALF_EVEN`) y `textDocument/formatting` (devolviendo `TextEdit` idempotente de `velo-fmt`).
- `AT-33d`: Validación de `velo --help` y `velo doctor` listando `lsp`, manejo robusto de errores de sintaxis parciales sin crashear el servidor LSP, y existencia de `SECURITY.md`, `SECURITY.es.md`, `editors/README.md` y `editors/README.es.md`.
