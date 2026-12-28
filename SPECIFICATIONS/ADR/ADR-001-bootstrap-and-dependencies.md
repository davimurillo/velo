# VELO-ADR-001: Compilador Bootstrap en Rust y Política Cero Dependencias en el Núcleo

- **ID:** `VELO-ADR-001`
- **Versión:** `1.0.0`
- **Estado:** Aprobado
- **Fecha:** 2026-12-28

## Contexto

VELO requiere un compilador inicial (*bootstrap*) robusto, seguro en memoria, determinista y mantenible durante años. Asimismo, la Regla Fundamental #4 prohíbe introducir dependencias innecesarias, y el motor decimal financiero (§6) debe ser nativo, exacto y portable a entornos embebidos y bare-metal.

## Decisión

1. **Lenguaje implementador del compilador inicial:** Rust estable (fijado en `rust-toolchain.toml`). VELO permanece completamente independiente de Rust a nivel de sintaxis, semántica, IR, ABI y ejecución.
2. **Núcleo del compilador con cero dependencias externas:** Los crates `velo-span`, `velo-diagnostics`, `velo-lexer`, `velo-ast`, `velo-parser`, `velo-resolve`, `velo-types`, `velo-semantic`, `velo-ownership`, `velo-effects`, `velo-ir`, `velo-optimizer` y `velo-driver` utilizan exclusivamente `std` de Rust (cero crates de terceros).
3. **Runtime `#![no_std]` con cero dependencias externas:** `velo-rt-abi`, `velo-rt-core`, `velo-rt-decimal` y `velo-rt-memory` se implementan sin crates externos (sin `rust_decimal` ni `bigdecimal` externos) y son compatibles con `#![no_std]` desde el origen.
4. **Periferia mínima y auditable:** Solo se permiten dependencias externas auditadas con licencia MIT/Apache-2.0 cuando evitan duplicar infraestructura estándar de formato binario:
   - `wasm-encoder` (generación de módulos WebAssembly conformes).
   - `wasmparser` (únicamente en `dev-dependencies` para verificación estricta de módulos emitidos).
   - `inkwell` (opcional bajo feature flag `llvm-backend` en Hito 5).

## Consecuencias

- Compilación rápida del workspace, superficie de ataque mínima y control absoluto sobre el motor decimal exacto.
- Requiere implementar manualmente lexer, parser (descendente recursivo + Pratt), renderizador de diagnósticos y aritmética decimal de 128 bits / precisión arbitraria, lo cual proporciona control total y claridad arquitectónica.
