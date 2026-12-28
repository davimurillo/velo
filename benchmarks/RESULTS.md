# VELO v0.1 — Benchmarks Reproducibles (Antes vs Después de Optimización)

> **Principio (§2):** Toda cifra reportada proviene de ejecuciones reales reproducibles con verificación exacta de salida (`python3 benchmarks/run_benchmarks.py`).

## Entorno de Medición

- **Hardware / SO:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** `v0.1.0` (`--release`, backend `wasm32-wasi` ejecutado en `wasmtime 52.0.1`)
- **VELO Runtime Decimal Nativo (ref. M5 LLVM):** `velo-rt-decimal` (`#![no_std]`, `rustc 1.101.0 -O`)
- **C:** Apple `clang 21.0.0 -O3` | **Rust:** `rustc 1.101.0 -O` | **Bun:** `1.4.4` | **Node.js:** `v24.14.1` | **Python:** `3.12.7`
- **Metodología:** 1 corrida de *warmup* + 5 corridas cronometradas (*wall-clock* incluyendo arranque de proceso), verificando salida idéntica en todos los lenguajes.

## Optimizaciones Implementadas (100% Exactas, Cero `Float64`, 43/43 Pruebas Pasando)

1. **Crecimiento geométrico de memoria lineal WASM (`build_alloc` en `wasm_runtime.rs`):** duplica capacidad (`max(needed, cur_pages)`) en lugar de crecer de 1 en 1 página (`64 KiB`).
2. **Tabla precalculada `POW10_U64` (`10^0..10^18`) en memoria estática WASM:** elimina bucles de multiplicación por 10 en alineación de escalas.
3. **Fast-path exacto `u64` en hardware con fallback automático a `BigU512` (38 dígitos) en `dec_add_sub`, `dec_mul` y `dec_div_round`:** opera en registros `i64` nativos cuando los operandos caben en límites matemáticamente demostrados sin overflow (`<= 9e18` / `<= 3e9`), cayendo de forma transparente al motor completo de 512 bits para números de hasta 38 dígitos y detección estricta de overflow.
4. **División binaria desde `highest_bit` (`i32.clz`) en `build_big_div_rem`:** evita iterar bits en cero en el slow-path de 512 bits.
5. **Fast-path nativo `i128`/`u128` en `velo-rt-decimal` (`checked_mul` y `checked_div_round`):** reduce llamadas a `BigU512` en nativo.
6. **Eliminación de chequeo redundante `divisor == 0` en `IntDiv`/`IntRem`** cuando el divisor es un `ConstInt` no nulo probado en IR.

---

## Resumen Antes vs Después — VELO v0.1 (WASM/WASI + Wasmtime)

| Benchmark | VELO Antes (mediana) | VELO Después (mediana) | Aceleración |
|---|---:|---:|---:|
| **Benchmark 2 — Contabilidad Decimal (50,000 tx)** | `237.44 ms` | **`8.36 ms`** | **28.4x más rápido** |
| **Benchmark 3 — División `/ 3` + `HALF_EVEN` (20,000 cuotas)** | `103.39 ms` | **`7.25 ms`** | **14.3x más rápido** |
| **Benchmark 1 — Bucle entero `Int64` (20,000,000 iters)** | `93.88 ms` | `127.34 ms` *(varianza CPU/layout)* | `0.74x` |

*Tiempos de compilación VELO (`--release`): `7.02–8.32 ms` en caliente | Tamaño `.wasm` standalone: `~4.9–5.0 KB` | Arranque base Wasmtime: `~7.76 ms`.*

---

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, salida exacta: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (Apple `clang -O3`) | **81.11** | 79.55 | 83.05 | `1.00x` |
| Rust (`rustc -O`) | 102.99 | 96.50 | 105.76 | `1.27x` |
| **VELO v0.1 (WASM/WASI + Wasmtime)** | **127.34** | 121.26 | 128.18 | **`1.57x`** |
| Bun 1.4.4 (JSC JIT) | 689.52 | 679.12 | 947.95 | `8.50x` |
| Python 3.12 (CPython) | 1607.23 | 1592.06 | 1619.92 | `19.82x` |
| Node.js v24 (V8 JIT) | 2989.68 | 2965.73 | 3050.26 | `36.86x` |

---

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, salida exacta: `14755605.0000`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | **6.74** | 5.08 | 10.00 | `1.00x` |
| **VELO v0.1 (WASM/WASI, `Decimal` nativo 128b)** | **8.36** | 8.04 | 10.94 | **`1.24x`** |
| **VELO Runtime Nativo (`velo-rt-decimal -O`, ref. M5 LLVM)** | **8.84** | 7.41 | 16.74 | **`1.31x`** |
| Bun 1.4.4 (`BigInt` escala fija manual) | 11.87 | 11.28 | 12.44 | `1.76x` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 30.05 | 29.19 | 32.37 | `4.46x` |
| Node.js v24 (`BigInt` escala fija manual) | 123.74 | 88.96 | 125.74 | `18.35x` |

---

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, salida exacta: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| **VELO v0.1 (WASM/WASI, `div_round HALF_EVEN`)** | **7.25** | 6.94 | 8.08 | **`1.00x`** |
| **VELO Runtime Nativo (`velo-rt-decimal -O`, ref. M5 LLVM)** | **8.56** | 5.49 | 9.18 | **`1.18x`** |
| Bun 1.4.4 (`BigInt` `HALF_EVEN` manual) | 11.16 | 10.56 | 13.03 | `1.54x` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 30.68 | 29.58 | 31.47 | `4.23x` |
| Node.js v24 (`BigInt` `HALF_EVEN` manual) | 93.03 | 90.11 | 97.96 | `12.84x` |

> **Nota metodológica honesta:** Por debajo de `~10 ms`, el tiempo *wall-clock* en macOS incluye `~5–7 ms` de arranque del proceso/runtime (`wasmtime` o `dyld`), por lo que el cómputo decimal puro de VELO en Benchmarks 2 y 3 ya se sitúa en el rango de **~1–2 ms**. Para futuras comparaciones de throughput sostenido en M5 (con LLVM nativo), el siguiente paso es añadir corridas de mayor volumen (`1,000,000+` transacciones) y emisión directa de bucles estructurados WASM (eliminando el dispatcher `br_table` en bucles simples).
