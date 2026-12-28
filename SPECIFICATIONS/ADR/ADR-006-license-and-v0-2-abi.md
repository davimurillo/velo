# VELO-ADR-006: Licencia Dual Permisiva (`MIT OR Apache-2.0`) y Evolución Aditiva de ABI (`VELO_ABI_V0_2`)

- **ID:** `VELO-ADR-006`
- **Versión:** `1.0.0`
- **Estado:** Aprobado
- **Fecha:** 2026-12-28

## Contexto

1. Durante el arranque de `v0.1.0`, el archivo `LICENSE` inicial en GitHub correspondía a `GPL-3.0`, mientras que `Cargo.toml` declaraba `license = "MIT OR Apache-2.0"`. Dado que VELO admite enlazado estático de su runtime modular (`velo-rt-core`, `velo-rt-decimal`, `velo-rt-memory`, `velo-rt-ffi`) en aplicaciones comerciales, financieras, embebidas e industriales, una licencia copyleft fuerte generaría fricción legal de adopción.
2. El ciclo `v0.2.0` (hitos M7–M11) introduce tipos compuestos en memoria (`struct`, tuplas, `enum`), colecciones con verificación de límites (*bounds checking*) e interoperabilidad Nivel 1 (`extern "C"` y bindings WebAssembly). Se requiere versionado explícito y aditivo de la ABI y de la IR.

## Decisión

1. **Licencia oficial dual `MIT OR Apache-2.0`:**
   - El compilador, el runtime modular, las herramientas (`velo`, `vpm`, `velo-fmt`) y la biblioteca estándar de VELO se distribuyen bajo licencia dual **`MIT OR Apache-2.0`**, a elección del usuario.
   - Aporta máxima compatibilidad permisiva (`MIT`) y concesión explícita de patentes (`Apache-2.0`), alineada con el ecosistema moderno de compiladores y runtimes embebibles.
   - Se unifican `LICENSE` y `Cargo.toml` bajo esta licencia.
2. **ABI aditiva `VELO_ABI_V0_2` (`0x0000_0200`):**
   - `VELO_ABI_MAJOR = 0`, `VELO_ABI_MINOR = 2`, `VELO_ABI_PATCH = 0`.
   - Todos los códigos `AbiStatus` `0..=8` de `v0.1.0` permanecen inmutables en valor numérico y significado.
   - Se reserva y registra `AbiStatus::IndexOutOfBounds = 9` para verificación determinista de límites en colecciones.
   - Las funciones C-ABI existentes de `velo-rt-ffi` (`velo_abi_v0_1_*`) permanecen estables y compatibles durante la serie `0.2.x` mientras se añaden símbolos `velo_abi_v0_2_*` para las nuevas capacidades.
3. **VELO IR `v0.2.0`:**
   - `VELO_IR_VERSION = (0, 2, 0)` extiende de manera aditiva los tipos e instrucciones de `VELO-SPEC-005` para structs, tuplas, acceso/mutación de campos y préstamos de campos, manteniendo el verificador obligatorio de invariantes.
