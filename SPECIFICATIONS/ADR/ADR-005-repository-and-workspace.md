# VELO-ADR-005: Estructura del Repositorio, Cargo Workspace y Runtime Modular

- **ID:** `VELO-ADR-005`
- **Versión:** `1.0.0`
- **Estado:** Aprobado
- **Fecha:** 2026-12-28

## Contexto

La estructura sugerida en §14 organiza especificaciones, compilador, runtime, biblioteca estándar, VPM, herramientas y pruebas. Para garantizar separación estricta de responsabilidades (Regla #3) y runtime modular con ABI versionada (§9), se documentan ajustes precisos sobre §14.

## Decisión

1. **Workspace virtual Rust:** `Cargo.toml` raíz agrupa todos los crates de `compiler/*` y `runtime/*` con versión de espacio de trabajo compartida (`0.1.0`) y reglas de lint estrictas.
2. **Crates adicionales en `compiler/`:**
   - `compiler/span`: `SourceMap`, `FileId`, `Span` (offsets UTF-8) para evitar dependencias circulares entre frontend y diagnósticos.
   - `compiler/resolve`: etapa dedicada a Name & Scope Resolution según el pipeline de §4.
   - `compiler/effects`: etapa dedicada a Effect & Permission Analyzer según §4.
   - `compiler/driver`: biblioteca orquestadora reutilizable por CLI, pruebas de integración y futuros LSP/IDEs.
   - `compiler/cli`: binario `velo`.
3. **Modularidad explícita en `runtime/`:**
   - `runtime/abi`: definiciones de contrato y versión `VELO_ABI_V0_1`.
   - `runtime/core`: núcleo mínimo `#![no_std]`.
   - `runtime/decimal`: motor decimal financiero `#![no_std]` compartido entre compilador y runtime.
   - `runtime/memory`: allocators configurables (progresivo).
   - `runtime/io`: puente mínimo de E/S bajo capacidades.
4. **Gobernanza y pruebas negativas:**
   - `SPECIFICATIONS/REGISTRY.md` y `SPECIFICATIONS/ADR/` para trazabilidad formal.
   - `tests/negative/` dedicado explícitamente a casos que deben ser rechazados por el compilador con diagnósticos específicos.
