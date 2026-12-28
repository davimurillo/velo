# VELO-ADR-002: Estrategia de Backends — WebAssembly/WASI Primero y LLVM Nativo Segundo

- **ID:** `VELO-ADR-002`
- **Versión:** `1.0.0`
- **Estado:** Aprobado
- **Fecha:** 2026-12-28

## Contexto

La arquitectura objetivo (§4) contempla LLVM para código nativo y WebAssembly/WASI para portabilidad. El Paso 7 exige seleccionar el primer backend ejecutable mediante evaluación técnica documentada considerando complejidad, rendimiento, portabilidad, depuración, tiempo de implementación y compatibilidad futura, sin introducir backends experimentales como arquitectura definitiva.

## Decisión

1. **Primer backend compilado oficial (Hito 3): WebAssembly Core + WASI Preview 1** emitido directamente desde VELO IR validada mediante `wasm-encoder`, con ejecución verificada en `wasmtime`.
2. **Segundo backend compilado oficial (Hito 5): LLVM nativo** detrás del mismo trait `CodegenBackend`, generando código máquina nativo enlazado con `velo-runtime` mediante `VELO_ABI_V0_1`.
3. **Interfaz común:** Ningún pase anterior a `velo-codegen` puede depender de detalles de WASM ni de LLVM. Toda la semántica vive en VELO IR (`VELO-SPEC-005`).
4. **Verificación cruzada:** Cuando ambos backends estén activos (M5), las pruebas de conformidad decimal y semántica se ejecutarán en ambos targets exigiendo equivalencia bit-a-bit en resultados observables.

## Justificación

- WebAssembly/WASI forma parte de los backends definitivos de §4 (no es código descartable).
- Cero dependencias nativas C++/LLVM en la fase inicial de iteración del lenguaje y la IR.
- Memoria lineal aislada y validación estricta de bytecode (alta depurabilidad).
- WASI sigue un modelo basado en capacidades alineado con la seguridad *Default Deny* de VELO.
- Determinismo idéntico en macOS (`arm64`), Linux y Windows.

## Consecuencias

- En Hito 3 los binarios ejecutables son módulos `.wasm` (WASI) ejecutados por `velo run` a través de `wasmtime`.
- El rendimiento nativo máximo y FFI nativo C/C++ se habilitan en Hito 5 con el backend LLVM sin rehacer frontend, semántica ni VELO IR.
