# VELO — Universal Programming Language

VELO es un lenguaje de programación independiente, multipropósito, seguro en memoria, determinista y con precisión decimal financiera nativa desde el compilador y el runtime.

## Principios Fundamentales

- **Especificaciones como fuente de verdad:** Ninguna característica se implementa sin contrato versionado en `SPECIFICATIONS/`.
- **Seguridad sin concesiones:** Inmutabilidad por defecto, cero conversiones implícitas, `Result<T, E>` obligatorio, ownership/borrowing y modelo *Default Deny* para efectos.
- **Precisión decimal nativa:** Literales decimales exactos por defecto (`0.1 + 0.2 == 0.3`), `Decimal<P, S>`, `BigDecimal`, modos de redondeo explícitos (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`), detección de overflow y tipos financieros (`Money<C>`, `Currency`, `Percentage`, `Rate`).
- **Compilador independiente:** El compilador inicial (*bootstrap*) está implementado en Rust; los programas de VELO compilan de forma independiente hacia WebAssembly/WASI y (en fases sucesivas) código nativo vía LLVM.

## Estructura del Repositorio

- `SPECIFICATIONS/` — Especificaciones formales versionadas, ADRs y registro maestro (`REGISTRY.md`).
- `compiler/` — Crates del compilador (`span`, `diagnostics`, `lexer`, `ast`, `parser`, `resolve`, `types`, `semantic`, `ownership`, `effects`, `ir`, `optimizer`, `codegen`, `driver`, `cli`).
- `runtime/` — Runtime modular `#![no_std]` con ABI versionada (`abi`, `core`, `decimal`, `memory`, `io`).
- `standard_library/` — Definiciones base del lenguaje.
- `tests/` — Pruebas unitarias, de integración, conformidad decimal y casos negativos.
- `examples/` — Programas VELO ejecutables de referencia.

## Estado del Proyecto

Consulte [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) para el estado real y auditado de cada especificación y funcionalidad (`DESIGNED`, `SPECIFIED`, `IMPLEMENTED`, `TESTED`, `VERIFIED`, `DEPRECATED`).
