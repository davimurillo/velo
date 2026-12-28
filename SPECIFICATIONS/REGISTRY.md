# VELO — Registro Maestro de Especificaciones y Funcionalidades

> **Regla de gobernanza:** Ninguna funcionalidad puede marcarse como `VERIFIED` sin evidencia reproducible de pruebas unitarias, de integración y casos negativos pasando.

## Leyenda de Estados

- `DESIGNED`: Decisiones arquitectónicas definidas y documentadas en ADR.
- `SPECIFIED`: Contrato formal versionado escrito en `SPECIFICATIONS/`.
- `IMPLEMENTED`: Código fuente implementado conforme a la especificación.
- `TESTED`: Pruebas unitarias y negativas implementadas y pasando.
- `VERIFIED`: Pruebas de integración y aceptación completas verificadas sin regresiones.
- `DEPRECATED`: Reemplazado por una versión superior documentada.

---

## 1. Registro de Decisiones Arquitectónicas (ADRs)

| ID | Versión | Título | Estado | Ubicación |
|---|---|---|---|---|
| `VELO-ADR-001` | 1.0.0 | Lenguaje del compilador bootstrap (Rust) y política cero dependencias en el núcleo | `VERIFIED` | `SPECIFICATIONS/ADR/ADR-001-bootstrap-and-dependencies.md` |
| `VELO-ADR-002` | 1.0.0 | Estrategia de backends: WebAssembly/WASI primero y LLVM nativo segundo | `VERIFIED` | `SPECIFICATIONS/ADR/ADR-002-backend-strategy.md` |
| `VELO-ADR-003` | 1.0.0 | Sistema numérico decimal nativo, literales `{decimal}`, división explícita y `Money` | `VERIFIED` | `SPECIFICATIONS/ADR/ADR-003-decimal-and-financial-types.md` |
| `VELO-ADR-004` | 1.0.0 | Sintaxis núcleo (`Unit`, terminación de sentencias, efectos en firmas y descarte explícito de `Result`) | `VERIFIED` | `SPECIFICATIONS/ADR/ADR-004-core-syntax-and-effects.md` |
| `VELO-ADR-005` | 1.0.0 | Estructura del repositorio, crates del workspace y runtime modular | `VERIFIED` | `SPECIFICATIONS/ADR/ADR-005-repository-and-workspace.md` |

---

## 2. Registro de Especificaciones Formales (v0.1)

| ID | Versión | Título | Estado | Ubicación |
|---|---|---|---|---|
| `VELO-SPEC-001` | 0.1.0 | Estructura Léxica y Tokens | `VERIFIED` | `SPECIFICATIONS/LANGUAGE_CORE/VELO-SPEC-001-lexical-structure.md` |
| `VELO-SPEC-002` | 0.1.0 | Gramática Formal (EBNF) y AST del Núcleo | `VERIFIED` | `SPECIFICATIONS/LANGUAGE_CORE/VELO-SPEC-002-grammar-and-ast.md` |
| `VELO-SPEC-003` | 0.1.0 | Sistema de Tipos y Reglas Semánticas v0.1 | `VERIFIED` | `SPECIFICATIONS/SEMANTICS/VELO-SPEC-003-types-and-semantics.md` |
| `VELO-SPEC-004` | 0.1.0 | Motor Decimal Financiero Nativo y Tipos Semánticos | `VERIFIED` | `SPECIFICATIONS/PRECISION_ENGINE/VELO-SPEC-004-precision-engine.md` |
| `VELO-SPEC-005` | 0.1.0 | VELO Intermediate Representation (VELO IR v0.1) | `VERIFIED` | `SPECIFICATIONS/INTERMEDIATE_REPRESENTATION/VELO-SPEC-005-velo-ir.md` |
| `VELO-SPEC-006` | 0.1.0 | Modelo de Errores, `Result<T,E>` y Diagnósticos Estructurados | `VERIFIED` | `SPECIFICATIONS/SEMANTICS/VELO-SPEC-006-errors-and-diagnostics.md` |
| `VELO-SPEC-007` | 0.1.0 | Modelo de Módulos, Runtime Modular y ABI v0.1 | `VERIFIED` | `SPECIFICATIONS/RUNTIME/VELO-SPEC-007-modules-runtime-abi.md` |
| `VELO-SPEC-008` | 0.1.0 | Ownership, Borrowing, Efectos y Perfiles del Lenguaje | `VERIFIED` | `SPECIFICATIONS/MEMORY_ENGINE/VELO-SPEC-008-memory-effects-profiles.md` |

---

## 3. Matriz de Funcionalidades (Fase 1 — M0 a M3)

| Componente | Especificación | Estado | Evidencia de pruebas |
|---|---|---|---|
| `velo-span` & `velo-diagnostics` | `VELO-SPEC-006` | `VERIFIED` | Unitarias (`velo-span`, `velo-diagnostics`) + `AT-02` (texto y JSON) |
| `velo-lexer` | `VELO-SPEC-001` | `VERIFIED` | Unitarias (`velo-lexer`) + `AT-02` (decimales exactos, negativos `E0001–E0005`) |
| `velo-ast` & `velo-parser` | `VELO-SPEC-002` | `VERIFIED` | Unitarias (`velo-parser`) + `AT-02` (recuperación de múltiples errores) |
| `velo-resolve` | `VELO-SPEC-003`, `VELO-SPEC-007` | `VERIFIED` | Unitarias (`velo-resolve`) + `tests/negative/negative_cases.rs` |
| `velo-types` & `velo-semantic` | `VELO-SPEC-003`, `VELO-SPEC-004` | `VERIFIED` | Unitarias (`velo-types`, `velo-semantic`) + `AT-06`, `AT-07`, `AT-08`, `AT-09` |
| `velo-rt-decimal` (`#![no_std]`) | `VELO-SPEC-004` | `VERIFIED` | 8 unitarias + paridad diferencial nativo vs WASM en `AT-04`, `AT-05`, `AT-05b` |
| `velo-ir` & verificador de IR | `VELO-SPEC-005` | `VERIFIED` | Unitarias (`velo-ir`) + `AT-10` (orden izq.->der.) + `AT-13` (IR corrupta rechazada) |
| `velo-optimizer` (constant folding decimal) | `VELO-SPEC-004`, `VELO-SPEC-005` | `VERIFIED` | Unitarias (`velo-optimizer`) + `AT-04` (`--opt-level 0` y `1`) |
| `velo-codegen` (WASM/WASI) | `VELO-SPEC-005`, `VELO-SPEC-007` | `VERIFIED` | `AT-03`, `AT-04`, `AT-05`, `AT-05b`, `AT-06`, `AT-08`, `AT-10` ejecutados en Wasmtime |
| `velo-rt-abi`, `velo-rt-core`, `velo-rt-io` | `VELO-SPEC-007` | `VERIFIED` | Unitarias (`velo-rt-abi`) + `AT-01`, `AT-03` |
| `velo-driver` & `velo` CLI | `VELO-SPEC-006`, `VELO-SPEC-007` | `VERIFIED` | `AT-01` (`velo doctor`), `AT-03` (`velo run`), `AT-09` (`--deny`), `AT-02` (`--format json`) |
| `velo-ownership` (CFG borrow checker + NLL) | `VELO-SPEC-008` | `VERIFIED` | Unitarias (`velo-ownership`) + `AT-11a..d` (`E0402–E0404`, loops, ramas, NLL, `?`) |
| `velo-effects` (verificador transitivo *Default Deny*) | `VELO-SPEC-008` | `VERIFIED` | Unitarias (`velo-effects`) + `AT-12a..c` (`E0501`, `E0502`, perfiles `easy`/`pro`/`systems`) |
| Backend LLVM Nativo (`--target native` + `velo-rt-ffi`) | `VELO-SPEC-005`, `VELO-SPEC-007` | `VERIFIED` | `tests/integration/backend_parity.rs` (paridad bit-a-bit WASM vs LLVM nativo + `VELO_ABI_V0_1`) |
