<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="200" />
</p>

# VELO (*Versatile Engineering Language & Operations*) — Registro Maestro de Especificaciones y Funcionalidades (`v0.1.0` → `v0.9.0`)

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
| `VELO-ADR-006` | 1.0.0 | Licencia dual `MIT OR Apache-2.0` y evolución aditiva de ABI (`VELO_ABI_V0_2`) | `VERIFIED` | `SPECIFICATIONS/ADR/ADR-006-license-and-v0-2-abi.md` |
| `VELO-ADR-007` | 1.0.0 | Estrategia de monomorfización de generics, traits y evolución aditiva `VELO_ABI_V0_3` | `VERIFIED` | `SPECIFICATIONS/ADR/ADR-007-generics-monomorphization-and-v0-3-abi.md` |
| `VELO-ADR-008` | 1.0.0 | Enteros de ancho fijo, conversiones sin pérdida silenciosa y evolución aditiva `VELO_ABI_V0_4` | `VERIFIED` | `SPECIFICATIONS/ADR/ADR-008-fixed-ints-bitwise-and-v0-4-abi.md` |

---

## 2. Registro de Especificaciones Formales (`v0.1.0`)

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
| `VELO-SPEC-009` | 0.1.0 | Toolchain `velo`, `velo test`, `velo fmt` y Manifiesto VPM (`velo.toml`) | `VERIFIED` | `SPECIFICATIONS/TOOLCHAIN/VELO-SPEC-009-toolchain-and-vpm.md` |
| `VELO-SPEC-010` | 0.2.0 | Structs Nominales, Bloques `impl` y Tuplas (Hito M7) | `VERIFIED` | `SPECIFICATIONS/LANGUAGE_CORE/VELO-SPEC-010-structs-impl-tuples.md` |
| `VELO-SPEC-011` | 0.2.0 | Enums con Datos (ADTs), `Option<T>` y `match` Exhaustivo (Hito M8) | `VERIFIED` | `SPECIFICATIONS/LANGUAGE_CORE/VELO-SPEC-011-enums-option-match.md` |
| `VELO-SPEC-012` | 0.2.0 | Módulos Multi-Archivo (`import`), Visibilidad `pub`, `std::core` y `velo.lock` (Hito M9) | `VERIFIED` | `SPECIFICATIONS/RUNTIME/VELO-SPEC-012-modules-stdlib-vpm-lock.md` |
| `VELO-SPEC-013` | 0.2.0 | Colecciones Seguras (`Vec<T>`), `String` Dinámico, `for`, `Percentage`, `DynamicMoney` y `runtime/memory` (Hito M10) | `VERIFIED` | `SPECIFICATIONS/MEMORY_ENGINE/VELO-SPEC-013-collections-strings-for-memory.md` |
| `VELO-SPEC-014` | 0.2.0 | Interoperabilidad Nivel 1 (`extern "C"`, `ffi.unsafe`, `--emit-c-header` y `--emit-web-bindings`) (Hito M11) | `VERIFIED` | `SPECIFICATIONS/INTEROPERABILITY/VELO-SPEC-014-interop-level1-ffi-bindings.md` |
| `VELO-SPEC-015` | 0.3.0 | Generics Monomorfizados, `trait`, `impl Trait for Type` y Trait Bounds (Hito M12) | `VERIFIED` | `SPECIFICATIONS/LANGUAGE_CORE/VELO-SPEC-015-generics-and-traits.md` |
| `VELO-SPEC-016` | 0.3.0 | Funciones como Valores, Closures (`\|x\| ...`), Combinadores y Slices Seguros (`&[T]`) (Hito M13) | `VERIFIED` | `SPECIFICATIONS/LANGUAGE_CORE/VELO-SPEC-016-functions-closures-slices.md` |
| `VELO-SPEC-017` | 0.3.0 | `HashMap<K, V>` Determinista, Primitivas de `String`, Parsing Seguro y `std::text` (Hito M14) | `VERIFIED` | `SPECIFICATIONS/MEMORY_ENGINE/VELO-SPEC-017-hashmap-and-std-text.md` |
| `VELO-SPEC-018` | 0.3.0 | Concurrencia Estructurada (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`, `fail_fast`) (Hito M15) | `VERIFIED` | `SPECIFICATIONS/RUNTIME/VELO-SPEC-018-structured-concurrency.md` |
| `VELO-SPEC-019` | 0.3.0 | Interoperabilidad Nivel 2 (`VeloDecimal`, `#[repr(C)]`), `velo doc` y Cierre `v0.3.0` (Hito M16) | `VERIFIED` | `SPECIFICATIONS/INTEROPERABILITY/VELO-SPEC-019-interop-level2-and-doc.md` |
| `VELO-SPEC-020` | 0.4.0 | Enteros de Ancho Fijo (`Int8..UInt64`), Operadores Bit a Bit, `Bytes` y `std::hash` (SHA-256) (Hito M17) | `VERIFIED` | `SPECIFICATIONS/LANGUAGE_CORE/VELO-SPEC-020-fixed-ints-bitwise-bytes.md` |
| `VELO-SPEC-021` | 0.4.0 | Heap Controlado (`Box<T>`), ADTs Recursivos, Slices Mutables (`&mut [T]`) y `HashSet<T>` Determinista (Hito M18) | `VERIFIED` | `SPECIFICATIONS/MEMORY_ENGINE/VELO-SPEC-021-box-mut-slices-hashset.md` |
| `VELO-SPEC-022` | 0.4.0 | E/S Real de Sistema (`std::fs`, `std::io`, `std::env`, `std::process`) y CSPRNG (`std::crypto`) bajo *Default Deny* (Hito M19) | `VERIFIED` | `SPECIFICATIONS/RUNTIME/VELO-SPEC-022-os-wasi-io-and-csprng.md` |
| `VELO-SPEC-023` | 0.4.0 | Perfil `VELO SYSTEMS` (`unsafe`, `*const T`/`*mut T`, `Arena`) y Primitivas Criptográficas (`zeroize`, `ct_*`) (Hito M20) | `VERIFIED` | `SPECIFICATIONS/MEMORY_ENGINE/VELO-SPEC-023-systems-unsafe-pointers-arena-ct.md` |
| `VELO-SPEC-024` | 0.4.0 | Prueba de Preparación para *Self-Hosting* en VELO Puro, Benchmarks y Cierre `v0.4.0` (Hito M21) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-024-self-hosting-readiness-and-v0-4-release.md` |
| `VELO-SPEC-025` | 0.5.0 | Motor Poscuántico Base: `std::sha3` (FIPS 202) y `std::crypto::pqc` `ML-KEM-768` (FIPS 203) en VELO Puro (Hito M22) | `VERIFIED` | `SPECIFICATIONS/SECURITY/VELO-SPEC-025-pqc-sha3-and-ml-kem-768.md` |
| `VELO-SPEC-026` | 0.5.0 | Cifrado Autenticado (`std::crypto::aead` ChaCha20-Poly1305 RFC 8439) y Sobre Híbrido Poscuántico (`ML-KEM-768 + AEAD`) en VELO Puro (Hito M23) | `VERIFIED` | `SPECIFICATIONS/SECURITY/VELO-SPEC-026-aead-chacha20-poly1305-and-pqc-envelope.md` |
| `VELO-SPEC-027` | 0.5.0 | Firmas Digitales Poscuánticas: `std::crypto::pqc_dsa` `ML-DSA-65` (NIST FIPS 204) en VELO Puro (Hito M24) | `VERIFIED` | `SPECIFICATIONS/SECURITY/VELO-SPEC-027-pqc-ml-dsa-65.md` |
| `VELO-SPEC-028` | 0.5.0 | Bóveda Financiera Poscuántica, Interop en Vivo OpenSSL 3.6.2, Benchmarks PQC y Cierre `v0.5.0` (Hito M25) | `VERIFIED` | `SPECIFICATIONS/SECURITY/VELO-SPEC-028-pqc-financial-vault-and-v0-5-release.md` |
| `VELO-SPEC-029` | 0.6.0 | Política de Seguridad (`SECURITY.md`) y Servidor de Lenguaje `velo lsp` (LSP 3.17 Cero Dependencias) (Hito M26) | `VERIFIED` | `SPECIFICATIONS/TOOLCHAIN/VELO-SPEC-029-lsp-and-security-policy.md` |
| `VELO-SPEC-030` | 0.6.0 | `velo test` v2: Property-Based Testing con Shrinking (`std::testing`) y Efectos Mockeables Deterministas (Hito M27) | `VERIFIED` | `SPECIFICATIONS/TOOLCHAIN/VELO-SPEC-030-testing-v2-property-and-mock-effects.md` |
| `VELO-SPEC-031` | 0.6.0 | Compilador *Self-Hosting* `veloc` Etapa 1 (Parte 1: Lexer, Parser, AST y Diagnósticos JSON en 100% VELO Puro) (Hito M28) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-031-veloc-stage1-lexer-parser-ast.md` |
| `VELO-SPEC-032` | 0.6.0 | Compilador *Self-Hosting* `veloc` Etapa 1 (Parte 2: Verificador Semántico, Decimales Exactos y Lanzamiento `v0.6.0`) (Hito M29) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-032-veloc-stage1-checker-and-v0-6-release.md` |
| `VELO-SPEC-033` | 0.7.0 | Compilador *Self-Hosting* `veloc` Etapa 2 (Parte 1: `VELO IR` Tipado, `verify_ir`, Emisor Binario WebAssembly 1.0 y `veloc build` Autónomo en VELO Puro) (Hito M30) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-033-veloc-stage2-ir-and-wasm-codegen.md` |
| `VELO-SPEC-034` | 0.7.0 | Compilador *Self-Hosting* `veloc` Etapa 2 (Parte 2: Tipos Compuestos, Colecciones, Enteros Fijos, WASI OS/I/O, Módulos y Bootstrap Completo) (Hito M31) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-034-veloc-stage2-composites-wasi-and-self-hosting.md` |
| `VELO-SPEC-035` | 0.7.0 | Compilador *Self-Hosting* `veloc` Etapa 3 (Parte 1: Generics & Traits Monomorfizados, Closures & Combinadores, `Box<T>` y Perfil `VELO SYSTEMS`) (Hito M32) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-035-veloc-stage3-generics-closures-systems.md` |
| `VELO-SPEC-036` | 0.7.0 | Compilador *Self-Hosting* `veloc` Etapa 3 (Parte 2: `extern "C"` FFI, Concurrencia Estructurada `TaskGroup<T>` y Paridad Completa) (Hito M33) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-036-veloc-stage3-part2-ffi-and-concurrency.md` |
| `VELO-SPEC-037` | 0.7.0 | Lanzamiento Oficial `VELO v0.7.0`: Compilador *Self-Hosting* `veloc` Completo y Benchmark 6 de Bootstrap (Hito M34) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-037-v0-7-release-and-self-hosting-bootstrap.md` |
| `VELO-SPEC-038` | 0.8.0 | Paridad de Seguridad Diagnóstica Stage 0 ↔ `veloc`: Arnés Diferencial con Trinquete y Ownership/Borrowing en VELO Puro (Hito M35) | `VERIFIED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-038-veloc-diagnostic-safety-parity.md` |
| `VELO-SPEC-039` | 0.8.0 | Motor `Decimal` Nativo en Línea: Caminos Rápidos, `div_round`, Especialización por Escala, Binarios Nativos Compactos (`-dead_strip`) y Runtime sin Pánicos | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-039-native-decimal-fast-paths.md` |
| `VELO-SPEC-040` | 0.8.0 | Distribución Binaria e Instalador (`install.sh`): paquetes macOS/Linux con `wasmtime` y runtime nativo incluidos, publicación por tag | `IMPLEMENTED` | `SPECIFICATIONS/TOOLCHAIN/VELO-SPEC-040-binary-distribution.md` |
| `VELO-SPEC-041` | 0.9.0 | `Decimal` Desempaquetado en WASM: Constantes Estáticas, Mantisas `i64` con Escala Estática o Dinámica y Desoptimización al Motor Exacto | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-041-wasm-unboxed-decimal.md` |
| `VELO-SPEC-042` | 0.9.0 | Regiones de Memoria por Llamada en WASM: liberación de lo reservado por una función al retornar | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-042-wasm-call-regions.md` |
| `VELO-SPEC-043` | 0.9.0 | `.to_string()`, `std::math` ampliado (`sqrt`, `pow`, `average`…) y `std::random` | `TESTED` | `SPECIFICATIONS/RUNTIME/VELO-SPEC-043-to-string-math-random.md` |
| `VELO-SPEC-044` | 0.9.0 | `std::time`: `Date`, `DateTime` UTC y reloj del sistema con `clock.read` / `--allow-clock` | `TESTED` | `SPECIFICATIONS/RUNTIME/VELO-SPEC-044-std-time.md` |
| `VELO-SPEC-045` | 0.10.0-dev | Regiones de Memoria por Bucle en WASM: liberación durante el bucle, conservando las variables vivas | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-045-wasm-loop-regions.md` |
| `VELO-SPEC-046` | 0.10.0-dev | Copias Independientes de `struct` y Tuplas `Copy` en los tres generadores de código | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-046-independent-copies.md` |
| `VELO-SPEC-047` | 0.10.0-dev | Un Solo Dueño por Colección, `.clone()` y cambios en el sitio (`g[0].push(x)`) | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-047-exclusive-collections.md` |
| `VELO-SPEC-048` | 0.10.0-dev | Liberación de Memoria en Nativo por Zonas (llamadas y bucles) | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-048-native-regions.md` |
| `VELO-SPEC-049` | 0.10.0-dev | Varios Hilos en Nativo (`.map`, `.filter`, `TaskGroup`) con el resultado de uno solo | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-049-native-threads.md` |
| `VELO-SPEC-050` | 0.10.0-dev | Archivos, Textos y Dispositivos sin Copias de Más | `TESTED` | `SPECIFICATIONS/COMPILER/VELO-SPEC-050-fewer-copies.md` |

---

## 3. Matriz de Funcionalidades (`VELO v0.1.0` — Hitos M0 a M6 Completados)

| Componente | Especificación | Estado | Evidencia de pruebas |
|---|---|---|---|
| `velo-span` & `velo-diagnostics` | `VELO-SPEC-006` | `VERIFIED` | Unitarias + `AT-02` (texto y `--format json`) |
| `velo-lexer` | `VELO-SPEC-001` | `VERIFIED` | Unitarias + `AT-02` (decimales exactos, negativos `E0001–E0005`) |
| `velo-ast` & `velo-parser` | `VELO-SPEC-002` | `VERIFIED` | Unitarias + `AT-02` (Pratt + recuperación multi-error) |
| `velo-resolve` | `VELO-SPEC-003`, `VELO-SPEC-007` | `VERIFIED` | Unitarias + `tests/negative/negative_cases.rs` |
| `velo-types` & `velo-semantic` | `VELO-SPEC-003`, `VELO-SPEC-004` | `VERIFIED` | Unitarias + `AT-06`, `AT-07`, `AT-08`, `AT-09` (incl. `W0101` en tail) |
| `velo-rt-decimal` (`#![no_std]`) | `VELO-SPEC-004` | `VERIFIED` | 8 unitarias + paridad diferencial nativo vs WASM en `AT-04`, `AT-05`, `AT-05b`, `AT-05c` |
| `velo-ir` & verificador de IR | `VELO-SPEC-005` | `VERIFIED` | Unitarias + `AT-10` (orden izq.→der.) + `AT-13` (IR corrupta rechazada) |
| `velo-optimizer` (constant folding exacto) | `VELO-SPEC-004`, `VELO-SPEC-005` | `VERIFIED` | Unitarias + `AT-04` (`--opt-level 0` y `1`) |
| `velo-ownership` (CFG borrow checker + NLL) | `VELO-SPEC-008` | `VERIFIED` | Unitarias + `AT-11a..d` (`E0402–E0404`, loops, ramas, NLL, `?`) |
| `velo-effects` (verificador transitivo *Default Deny*) | `VELO-SPEC-008` | `VERIFIED` | Unitarias + `AT-12a..c` (`E0501`, `E0502`, perfiles `easy`/`pro`/`systems`) |
| `velo-codegen` (WASM/WASI + LLVM Nativo) | `VELO-SPEC-005`, `VELO-SPEC-007` | `VERIFIED` | `tests/integration/backend_parity.rs` (paridad bit-a-bit WASM vs LLVM nativo) |
| `velo-rt-abi`, `core`, `io`, `ffi` (`VELO_ABI_V0_1`) | `VELO-SPEC-007` | `VERIFIED` | Unitarias + `AT-01`, `AT-03`, `backend_parity` |
| `velo-vpm` (`velo.toml`, SemVer, SHA-256) | `VELO-SPEC-009` | `VERIFIED` | Unitarias (`velo-vpm` + vectores NIST SHA-256) + `toolchain_acceptance` |
| `velo-fmt` (formateador canónico idempotente) | `VELO-SPEC-009` | `VERIFIED` | Unitarias (`velo-fmt`) + `toolchain_acceptance` (`--check` + idempotencia) |
| `velo-driver` & `velo` CLI (`new`/`init`/`test`/`fmt`/`check`/`build`/`run`/`doctor`) | `VELO-SPEC-006`, `VELO-SPEC-007`, `VELO-SPEC-009` | `VERIFIED` | `toolchain_acceptance` (flujo completo WASM y LLVM nativo) |

---

## 4. Matriz de Funcionalidades (`VELO v0.2.0` — Hitos M7 a M11 Completados y Verificados)

| Componente | Especificación | Estado | Evidencia de pruebas |
|---|---|---|---|
| Licencia dual `MIT OR Apache-2.0` & `VELO_ABI_V0_2` (`0x0000_0200`) | `VELO-ADR-006` | `VERIFIED` | `velo-rt-abi` + `AT-01` (`velo doctor`) |
| `struct` nominales, `impl` (`self`/`&self`/`&mut self`) y Tuplas (`.0`, `.0.1`) | `VELO-SPEC-010` | `VERIFIED` | `AT-14a..d` (paridad bit-a-bit WASM vs LLVM nativo + `E0309`, `E0311`, `E0312`, `E0401–E0403`, `E0501`) + `examples/structs_and_impl.velo` |
| `enum` (ADT), `Option<T>`, `match` exhaustivo y `String ==` | `VELO-SPEC-011` | `VERIFIED` | `AT-15a..d` (paridad bit-a-bit WASM vs LLVM, `AbiStatus::UnwrapNone`, `E0310`, `W0102`, `E0311`, `E0312`, `E0402`) + `examples/enums_and_match.velo` |
| Módulos multi-archivo (`import`), privacidad `pub`, `std::core` y `velo.lock` | `VELO-SPEC-012` | `VERIFIED` | `AT-16a..c` (`std::math`, `std::finance`, proyecto multi-paquete + `velo test` + `velo lock --check` SHA-256 + `E0204–E0206`, `E0501`) + `examples/stdlib_finance.velo` |
| `Vec<T>`, `for`, `String` dinámico, `Percentage`, `DynamicMoney` y `velo-rt-memory` | `VELO-SPEC-013` | `VERIFIED` | `AT-17a..d` + `velo-rt-memory` (paridad bit-a-bit WASM vs LLVM, traps `IndexOutOfBounds (9)` y `CurrencyMismatch (6)`, `E0401–E0403`) + `examples/collections_and_for.velo` |
| Interop Nivel 1 (`extern "C"`, `ffi.unsafe`, `--emit-c-header`, `--emit-web-bindings`, `--link`, `.o`) | `VELO-SPEC-014` | `VERIFIED` | `AT-18a..c` (VELO→C99 real, C99 `-Wall -Wextra -Werror`→VELO `.h`/`.o`, Node.js v24↔WASM `.mjs`/`.d.ts`, `E0501`/`E0502`/`E0601`/`E0602`) + `examples/interop/` |

---

## 5. Matriz de Funcionalidades (`VELO v0.3.0` — Hitos M12 a M16 Completados y Verificados)

| Componente | Especificación | Estado | Evidencia de pruebas |
|---|---|---|---|
| Evolución aditiva `VELO_ABI_V0_3` (`0x0000_0300`) & `VELO IR v0.3.0` | `VELO-ADR-007` | `VERIFIED` | `velo-rt-abi` (`TaskCancelled=11`, `TaskFailed=12`) + `AT-01` + `AT-18` |
| Generics monomorfizados (`struct`, `enum`, `fn`, `impl`), `trait`, `impl Trait for Type`, bounds y `*expr` | `VELO-SPEC-015` | `VERIFIED` | `AT-19a..d` (paridad bit-a-bit WASM vs LLVM `O0`/`O1`, `impl` condicional `Boxed<T: Valued>`, `impl` en `Decimal`, `E0320`–`E0324`, Copy/Move `E0402`, efectos `E0501`, `match` `E0310`) + `examples/generics_and_traits.velo` |
| Funciones como valores (`fn(P...) -> R`), closures (`\|x\| ...`, `\|\| ...`), combinadores (`.map`/`.filter`/`.fold`) y slices seguros (`&[T]`) | `VELO-SPEC-016` | `VERIFIED` | `AT-20a..d` (paridad bit-a-bit WASM `call_indirect` vs LLVM `%VeloFn`/`%VeloSlice` `O0`/`O1`, closures anidados y retornados, 5 traps `IndexOutOfBounds (9)`, NLL `E0403`/`E0404`, Move `E0402`, ref/slice `E0312`, pureza `E0501`) + `examples/closures_and_slices.velo` |
| `HashMap<K, V>` determinista (FNV-1a 64-bit, orden de inserción), primitivas de `String`, `Decimal::parse`/`Int64::parse` y `std::text` | `VELO-SPEC-017` | `VERIFIED` | `AT-21a..d` (paridad bit-a-bit WASM vs LLVM `O0`/`O1`, rehash con tombstones, claves `String`/`Int64`/`Bool`/`Decimal` canónico `1.0==1.00`, `AbiStatus::InvalidFormat (5)` / `Overflow (1)`, `E0313`, `E0401`–`E0403`, `W0101`) + `standard_library/core/text.velo` + `examples/hashmap_and_text.velo` |
| Concurrencia estructurada (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`, `fail_fast`/`collect_all`, `velo-rt-task`) | `VELO-SPEC-018` | `VERIFIED` | `velo-rt-task` (2 unitarias `#![no_std]`) + `AT-22a..d` (paridad bit-a-bit WASM vs LLVM `O0`/`O1`, cancelación de hermanas `TaskCancelled=11`, espera de limpieza, preservación de errores secundarios, `effects [concurrency.task]` `E0501`, `E0401`/`E0402`/`E0301`/`W0101`) + `examples/structured_concurrency.velo` |
| Interoperabilidad Nivel 2 (`#[repr(C)]`, `VeloDecimal` 128-bit, `--emit-c-header`, `--emit-web-bindings`), `velo doc` y cierre `v0.3.0` | `VELO-SPEC-019` | `VERIFIED` | `AT-23a..d` (C99 `-std=c99 -Wall -Wextra -Werror`↔VELO con `VeloDecimal` >64-bit `hi=1` y `#[repr(C)]`, VELO→C99 `c_adjust_quote`, Node.js v24↔WASM con `BigInt` 28 dígitos + structs, `velo doc` sobre archivo y `standard_library/core`, 7 rechazos `E0602` en semántica/monomorfizador/parser) + `examples/interop/level2_exports.velo` + `examples/interop/c_level2_calls.velo` |

---

## 6. Matriz de Funcionalidades (`VELO v0.4.0` — Hitos M17 a M21 Completados y Verificados)

| Componente | Especificación | Estado | Evidencia de pruebas |
|---|---|---|---|
| Evolución aditiva `VELO_ABI_V0_4` (`0x0000_0400`, `AbiStatus 13..=17`) & `VELO IR v0.4.0` | `VELO-ADR-008` | `VERIFIED` | `velo-rt-abi` + `AT-01` + `AT-18` + `AT-23` |
| Enteros de ancho fijo (`Int8..UInt64`), operadores bit a bit (`& \| ^ ~ << >>`), `wrapping_*`/`rotate_*`, conversiones seguras (`from_*`/`try_from_*`/`wrapping_to_*`), `Bytes`/UTF-8 y `std::hash` (SHA-256 en VELO puro) | `VELO-SPEC-020` | `VERIFIED` | `AT-24a..d` (paridad bit-a-bit WASM vs LLVM `O0`/`O1`, 3 vectores oficiales NIST FIPS 180-4 SHA-256, validación UTF-8 RFC 3629 `InvalidUtf8 (17)`, 5 traps `Overflow`/`DivisionByZero`, `E0301`/`E0302`/`E0308`/`W0101`, `velo fmt --check`) + `standard_library/core/hash.velo` + `examples/bytes_and_sha256.velo` |
| Heap controlado (`Box<T>`), ADTs recursivos (`enum`/`struct`), slices mutables (`&mut [T]`, `.swap`, `ms[i] = x`) y `HashSet<T>` determinista | `VELO-SPEC-021` | `VERIFIED` | `AT-25a..d` (paridad bit-a-bit WASM vs LLVM `O0`/`O1`, evaluador AST `enum Expr` + lista enlazada `struct Node`, ordenamiento in-place `&mut [T]` con liberación NLL, `HashSet<String/UInt32/Decimal>` canónico, 5 traps `IndexOutOfBounds (9)`, `E0311`/`E0312`/`E0313`/`E0401`–`E0404`, `velo fmt --check`) + `examples/box_slices_and_hashset.velo` |
| E/S real de sistema (`std::fs`, `std::io`, `std::env`, `std::process`), CSPRNG (`std::crypto::random_bytes`) y sandbox *Default Deny* (`--allow-fs`, `--allow-env`, `--env`, `--allow-random`, `--`) | `VELO-SPEC-022` | `VERIFIED` | `AT-26a..d` (paridad bit-a-bit `stdout`/`stderr`/exit code WASM vs LLVM `O0`/`O1`, `NotFound (13)`/`PermissionDenied (14)`/`InvalidUtf8 (17)`/`InvalidFormat (5)`, bloqueo *Default Deny* + anti-*path-traversal* `../`, ocultamiento `__VELO_*`, CSPRNG `random_get`/`arc4random_buf` + SHA-256, `E0501`/`W0101`, `velo fmt --check`) + `standard_library/core/{fs,io,env,process,crypto}.velo` + `examples/os_io_and_csprng.velo` |
| Perfil `VELO SYSTEMS` (`unsafe { ... }`, `*const T`/`*mut T`, `Arena` determinista con NLL y `.reset_zeroize()`) y primitivas criptográficas (`std::crypto::{zeroize, ct_eq, ct_select_u8/i16/u32}`) | `VELO-SPEC-023` | `VERIFIED` | `AT-27a..d` (paridad bit-a-bit WASM vs LLVM `O0`/`O1`, `unsafe` bajo `--profile systems` + `effects [sys.unsafe]`, punteros crudos sobre `Int64`/`UInt8`/`Decimal`/`struct`, `Arena` con alineaciones 1/4/8/16 y `OutOfMemory (15)`/`InvalidFormat (5)`, `zeroize` volátil + `ct_eq`/`ct_select_*`, `E0501`/`E0502`/`E0503`/`E0401`–`E0404`/`E0312`, `velo fmt --check`) + `standard_library/core/crypto.velo` + `examples/systems_arena_and_crypto.velo` |
| Prueba de preparación para *self-hosting* en VELO puro, benchmarks `v0.4.0` y lanzamiento `VELO v0.4.0` | `VELO-SPEC-024` | `VERIFIED` | `AT-28a..c` (mini-compilador en VELO puro con lexer `Bytes`, parser recursivo `Box<Expr>`, `HashSet`/`HashMap`, `std::fs` + `--allow-fs`, SHA-256, `Arena::reset_zeroize`, paridad WASM vs LLVM `O0`/`O1`, `velo --version`/`doctor` `0.4.0`, `velo fmt --check`, `velo doc` sobre los 9 módulos `std::*`) + `examples/self_host_mini_compiler.velo` + `benchmarks/RESULTS.{md,es.md}` |

---

## 7. Matriz de Funcionalidades (`VELO v0.5.0` — Hitos M22 a M25 Completados y Verificados)

| Componente | Especificación | Estado | Evidencia de pruebas |
|---|---|---|---|
| Motor Poscuántico en VELO puro: `std::sha3` (NIST FIPS 202: `Keccak-f[1600]`, `sha3_256`, `sha3_512`, `shake128`, `shake256`) y `std::crypto::pqc` (NIST FIPS 203 `ML-KEM-768` con NTT/InvNTT *in-place*, reducción Barrett sin ramas, validaciones §7.2/§7.3, rechazo implícito en tiempo constante `ct_eq`/`ct_select_u8` y borrado volátil `zeroize`) | `VELO-SPEC-025` | `VERIFIED` | `AT-29a..d` (12 vectores oficiales NIST FIPS 202, KAT oficial NIST FIPS 203 / OpenSSL 3.6.2 bit-a-bit en `ek` 1184B / `dk` 2400B / `ct` 1088B / `ss` 32B, rechazo implícito exacto ante alteración de 1 bit, intercambio en vivo OS/WASI CSPRNG bajo `--allow-random` vs `PermissionDenied (14)`, rechazos `InvalidFormat (5)` §7.2/§7.3, `E0501`/`E0402`/`W0101`, `velo fmt --check`, `velo doc` y paridad WASM vs LLVM `O0`/`O1`) + `standard_library/core/{sha3,pqc}.velo` + `examples/pqc_ml_kem_768.velo` |
| Cifrado Autenticado en VELO puro (`std::crypto::aead` RFC 8439 `ChaCha20-Poly1305` con Poly1305 en extremidades de 26 bits sin ramas, `ct_eq`, `ct_select_u32`, `zeroize`) y Sobre Sellado Poscuántico (`VPQ\x01`: `ML-KEM-768 + SHAKE256 KDF + ChaCha20-Poly1305` `pqc_seal`/`pqc_open`) | `VELO-SPEC-026` | `VERIFIED` | `AT-30a..d` (vectores oficiales RFC 8439 §2.4.2, §2.5.2 y §2.8.2 *Sunscreen*, sobre poscuántico determinista verificado bit-a-bit contra OpenSSL 3.6.2 ML-KEM-768 + RFC 8439, rechazo `InvalidFormat (5)` ante alteración de 1 bit en las 5 zonas cabecera/`ct_kem`/`ct_aead`/`tag`/`aad`, flujo en vivo con CSPRNG `--allow-random` vs `PermissionDenied (14)`, `E0501`/`E0402`/`W0101`, `velo fmt --check`, `velo doc` y paridad WASM vs LLVM `O0`/`O1`) + `standard_library/core/{aead,pqc}.velo` + `examples/pqc_sealed_envelope.velo` |
| Firmas Digitales Poscuánticas en VELO puro: `std::crypto::pqc_dsa` (NIST FIPS 204 `ML-DSA-65`: `pk` 1,952 B / `sk` 4,032 B / `sig` 3,309 B, NTT/InvNTT Montgomery sin divisiones ni ramas sobre $q = 8380417$, `Decompose` exhaustivo, contexto de dominio FIPS 204, firma determinista y *hedged* con CSPRNG, `ct_eq`, `zeroize`) | `VELO-SPEC-027` | `VERIFIED` | `AT-31a..d` (KAT oficial NIST FIPS 204 / OpenSSL 3.6.2 `ML-DSA-65` bit-a-bit con contexto `"velo-tx-v1"`, rechazo `Ok(false)` ante alteración de 1 bit en mensaje/contexto/`c_tilde`/`z`/hints/clave pública, rechazo `InvalidFormat (5)` en tamaños inválidos y `ctx > 255`, firma *hedged* en vivo con CSPRNG `--allow-random` vs `PermissionDenied (14)`, `E0501`/`E0402`/`W0101`, `velo fmt --check`, `velo doc` y paridad WASM vs LLVM `O0`/`O1`) + `standard_library/core/pqc_dsa.velo` + `examples/pqc_ml_dsa_65.velo` |
| Bóveda Financiera Poscuántica integrada, interoperabilidad en vivo con OpenSSL 3.6.2, benchmarks reproducibles `v0.5.0` (incluyendo suite PQC) y lanzamiento oficial `VELO v0.5.0` (`VELO_ABI_V0_4`) | `VELO-SPEC-028` | `VERIFIED` | `AT-32a..c` (bóveda financiera exacta `Money<USD>` + `ML-DSA-65` + sobre `VPQ\x01` con persistencia cifrada en disco `--allow-fs` y cero fugas de texto plano, interoperabilidad en vivo VELO↔`openssl pkeyutl -decap`/`-verify` en WASM y LLVM Nativo, `velo --version`/`doctor` `0.5.0` + `ABI v0.4.0`, `velo fmt --check`, `velo doc` sobre los 13 módulos `std::*`) + `examples/pqc_financial_vault.velo` + `benchmarks/pqc_suite/bench.velo` + `benchmarks/RESULTS.{md,es.md}` |

---

## 8. Matriz de Funcionalidades (`VELO v0.6.0` — Hitos M26 a M29 Completados y Verificados)

| Componente | Especificación | Estado | Evidencia de pruebas |
|---|---|---|---|
| Política formal de seguridad bilingüe (`SECURITY.md` / `SECURITY.es.md`), servidor oficial **`velo lsp`** (LSP 3.17 cero dependencias sobre `stdio` con `AnalysisSnapshot` en `velo-driver`, `publishDiagnostics`, `hover`, `definition`, `completion`, `formatting` vía `velo-fmt` y `documentSymbol`) y guías de editores (`editors/README.{md,es.md}`) | `VELO-SPEC-029` | `VERIFIED` | Unitaria `velo-cli` (`json::tests`) + `AT-33a..d` (proceso `velo lsp` en vivo sobre `stdin`/`stdout`, `initialize`→`didOpen`→`didChange` con `E0305`/`E0501`→reparación→`shutdown`/`exit`, `hover` con tipo inferido/`effects`/`///`, `definition`, `documentSymbol`, `completion` `RoundingMode::`/`std::crypto::`, `formatting`, resiliencia ante sintaxis incompleta, `velo --help`/`doctor` y políticas `SECURITY.{md,es.md}`) |
| **`velo test` v2** y **`std::testing`** en VELO puro: PRNG determinista SplitMix64 (`Rng`), generadores y shrinking automático hacia contraejemplo mínimo (`check_i64`, `check_i64_pair`, `check_decimal` exacto sin `Float64`, `check_bytes`), `--seed <u64>`, `--filter <substr>`, sandbox de archivos efímero aislado por caso (`--mock-fs`, `--mock-fs-file`), CSPRNG determinista mockeable exclusivo de pruebas (`--mock-random`, `--mock-all`), paridad *Default Deny* en runner nativo y fix de tabla `funcref` WASM ante `call_indirect` sin closures | `VELO-SPEC-030` | `VERIFIED` | `AT-34a..d` (paridad bit-a-bit WASM vs LLVM Nativo para `Rng`/`check_*`/shrinking a `50`/`7`/`-50`/`(0,25)`/`1.25`/`[0xff]`, reproducción `--seed` + `--filter` + cero fuga `HOME` + rechazo de `--mock-*` en `velo run`, *Default Deny* sin flags en WASM y Nativo, aislamiento y bloqueo anti-escape `--mock-fs`, paridad bit-a-bit `--mock-random` con `Rng::new` y `ML-KEM-768`, ejemplo insignia `examples/property_testing_financial.velo`, `velo fmt --check` y completado `std::testing` en `velo lsp`) |
| Compilador *Self-Hosting* **`veloc` Etapa 1 (Parte 1)** en **100% VELO puro** (`veloc/velo.toml` + `veloc/src/{span,diag,token,lexer,ast,parser,main}.velo`): lexer completo `VELO-SPEC-001` (decimales exactos base-10, `0x`/`0b`/`0o`, sufijos, `/* */` anidados, `E0001..E0005`), AST tipado en arena y parser Pratt + descenso recursivo completo (genéricos `>>`, *struct shorthand*, `.0.1`, `match`, *closures*, `unsafe`, `extern "C"`, `#[repr(C)]`, recuperación `E0101..E0103`), CLI `lex`/`parse [--ast]`/`self-check` con JSON RFC 8259 y fix de lowering IR para `const`/`pub const` | `VELO-SPEC-031` | `VERIFIED` | `AT-35a..d` (`velo check`/`fmt --check`/`doc`/`test` de `veloc/`, regresión `const` en WASM y Nativo, **autoparseo real** de los 7 archivos propios `veloc/src/*.velo` con `"ok":true` y JSON bit-a-bit idéntico WASM vs LLVM Nativo, parseo sin errores de 10 archivos reales complejos incluyendo `pqc_financial_vault.velo` y `pqc_dsa.velo`, casos negativos `E0001..E0005`/`E0101` con recuperación multi-error y rechazo *Default Deny* sin `--allow-fs`) |
| Compilador *Self-Hosting* **`veloc` Etapa 1 (Parte 2)** y lanzamiento **`VELO v0.6.0`**: verificador semántico, de tipos, decimales exactos, mutabilidad y efectos *Default Deny* en 100% VELO puro (`veloc/src/checker.velo`), arena AST extendida (`ast.velo`/`parser.velo`), advertencias (`diag.velo` `W0101`), subcomando multi-archivo `veloc check [--deny unused-result]`, preservación aditiva de `VELO_ABI_V0_4` (`0x0000_0400`), Benchmark 5a/5b de `veloc` en `RESULTS.{md,es.md}` y documentación bilingüe sincronizada | `VELO-SPEC-032` | `VERIFIED` | `AT-36a..d` (`veloc check` **multi-archivo con 0 errores** sobre los 8 módulos `veloc/src/*.velo` — incluyendo `checker.velo` con 7,295 exprs — y ejemplos insignia con JSON bit-a-bit idéntico WASM vs LLVM Nativo; casos negativos `E0201`, `E0301`, `E0302`, `E0303`, `E0305`, `E0306`, `E0401`, `E0501` y `W0101` + `--deny unused-result`; `velo 0.6.0 --version`/`doctor`/`fmt`/`test`/`doc` y benchmarks `v0.6.0`) |

---

## 9. Matriz de Funcionalidades (`VELO v0.7.0` — Hitos M30 a M34 Completados y Verificados)

| Componente | Especificación | Estado | Evidencia de pruebas |
|---|---|---|---|
| Compilador *Self-Hosting* **`veloc` Etapa 2 (Parte 1)** (Hito M30): `VELO IR` tipada y verificada en 100% VELO puro ([`veloc/src/ir.velo`](../veloc/src/ir.velo), `parse_decimal_128`, `verify_ir` `E0901`, lowering izquierda-a-derecha, soporte de desplazamiento `UInt32`, rechazo explícito `E0701`), codificador binario WebAssembly 1.0 cero-dependencias ([`veloc/src/wasm_bin.velo`](../veloc/src/wasm_bin.velo)), generador WASM + WASI Preview 1 con runtime entero exacto `BigU512`/`Decimal128` de 6 modos de redondeo y cero floats ([`veloc/src/codegen_wasm.velo`](../veloc/src/codegen_wasm.velo)), más subcomandos `veloc emit-ir` y `veloc build [-o <salida.wasm>]` ([`veloc/src/main.velo`](../veloc/src/main.velo)) | `VELO-SPEC-033` | `VERIFIED` | `AT-37a..d` (`velo fmt --check veloc/src`, pruebas puras en `ir.velo`/`wasm_bin.velo`/`main.velo`, `veloc check` sobre los **11/11** módulos `veloc/src/*.velo` con 0 errores, `veloc build` y `veloc emit-ir` WASM vs LLVM Nativo emitiendo binarios `.wasm` **bit-a-bit idénticos** para `hello`, `decimal_exact` y bucles/recursión/`Money`/redondeo/`Result`/`?` ejecutados directamente en Wasmtime con paridad exacta vs Stage 0 y cero valtypes `f32`/`f64`, *Default Deny* FS y aborts negativos `E0305`/`E0306`/`E0401`/`E0701`) |
| Compilador *Self-Hosting* **`veloc` Etapa 2 (Parte 2)** (Hito M31): tipos compuestos (`struct`/`impl`, `enum`/`match`, tuplas, `Option`), colecciones dinámicas (`Vec<T>`, `Bytes`, `&[T]`/`&mut [T]`, `HashMap`, `HashSet`), enteros de ancho fijo, WASI Preview 1 modular *Default Deny* (`codegen_rt_wasi.velo`), carga multi-módulo, compilación de `std::hash` en VELO puro y bootstrap de punto fijo | `VELO-SPEC-034` | `VERIFIED` | `AT-38a..d` (`velo fmt --check veloc/src`, pruebas puras y `veloc check` sobre los **13/13** módulos con 0 errores y paridad WASM vs Nativo, `veloc build` de programas con tipos compuestos/colecciones/`std::hash`/`std::fs`/`std::env` bajo Wasmtime con paridad exacta frente a Stage 0 y *Default Deny*, punto fijo **`veloc2.wasm == veloc3.wasm`**) |
| Compilador *Self-Hosting* **`veloc` Etapa 3 (Parte 1)** (Hito M32): generics monomorfizados, `trait` / `impl Trait for Type` (incl. `Decimal` y condicionales) y *trait bounds* (`generics.velo`), funciones de primera clase `fn(...)`, *closures* capturantes (`call_indirect` + secciones WASM 4/9) y combinadores (`.filter`/`.map`/`.fold`), `Box<T>` con ADTs recursivos (`Expr`/`Node`) y hash canónico de `Decimal`, más perfil **`VELO SYSTEMS`** (`--profile systems`, `unsafe`, `*const T`/`*mut T`, `Arena` en `codegen_rt_sys.velo` y `std::crypto` con `random_bytes` WASI en `codegen_rt_wasi.velo`), preservando `E0701` solo para `extern "C"` y `TaskGroup` | `VELO-SPEC-035` | `VERIFIED` | `AT-39a..d` (`velo fmt --check veloc/src`, pruebas unitarias en `generics`/`codegen_rt_sys`/`wasm_bin`/`ir`/`main`, paridad bit-a-bit WASM vs Stage 0 sobre `examples/{generics_and_traits,closures_and_slices,box_slices_and_hashset,systems_arena_and_crypto}.velo`, `random_bytes` *Default Deny* vs `--allow-random`, 13 negativos `E0202`/`E0203`/`E0312`/`E0320`–`E0323`/`E0324`/`E0401`/`E0501`–`E0503`/`E0701` y punto fijo **`veloc2.wasm == veloc3.wasm`**) |
| Compilador *Self-Hosting* **`veloc` Etapa 3 (Parte 2)** (Hito M33): interoperabilidad `extern "C"` FFI (importaciones WASM `"env"`, exportaciones sin *mangling* `pub extern "C" fn`, `E0601`/`E0602`/`E0501`/`E0502`), concurrencia estructurada cooperativa (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`, `Error::{task_cancelled, task_failed, code}` y `effects [concurrency.task]` en `codegen_rt_task.velo`) y carga automática de módulos `std::*` en VELO puro (`std::text`, `std::math`, `std::finance`, `std::hash`, `std::sha3`, `std::testing`), eliminando el último límite `E0701` | `VELO-SPEC-036` | `VERIFIED` | `AT-40a..d` (`velo fmt --check veloc/src`, pruebas unitarias en `codegen_rt_task`/`ir`/`main`, paridad bit-a-bit WASM vs Stage 0 sobre `examples/structured_concurrency.velo`, compilación de `examples/interop/{c_calls,level2_exports}.velo`, negativos `E0601`/`E0602`/`E0501`/`E0502` y punto fijo **`veloc2.wasm == veloc3.wasm`**) |
| Lanzamiento oficial **`VELO v0.7.0`**: versión `0.7.0` en workspace, `veloc/velo.toml` y CLI (`--version`/`doctor`/`doc`/`lsp`) con `VELO_ABI_V0_4` intacta, **punto fijo de bootstrap de tres vías** (`veloc2.wasm == veloc3.wasm ==` salida de `veloc` LLVM Nativo, `965,730 B`), **Benchmark 6** (Stage 0 Rust `303.79 ms` vs `veloc` nativo `360.17 ms` vs `veloc` WASM `871.27 ms`) y documentación bilingüe sincronizada | `VELO-SPEC-037` | `VERIFIED` | `AT-41a..d` (`velo 0.7.0 --version`/`doctor` + `ABI v0.4.0`, `veloc/velo.toml` `0.7.0`, cadena `veloc1→veloc2→veloc3` bajo WASM/WASI y `veloc_native` idénticas bit a bit con `"ir_verified":true`, `velo fmt --check veloc/src` + `veloc check` con 0 errores/0 advertencias sobre los 16 módulos, `RESULTS.{md,es.md}` con `Benchmark 6`, `CHANGELOG`/`README`/`docs`/`SECURITY` en `v0.7.0` sin marcas de desarrollo pendientes, y cero referencias personales) + `benchmarks/run_benchmarks.py` |
