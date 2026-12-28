# VELO — Benchmarks Reproducibles (WASM/WASI + LLVM Nativo)

> 🌐 **Idioma / Language:** [English (`RESULTS.md`)](RESULTS.md) | **Español**
>
> **Principio (§2):** Toda cifra reportada proviene de ejecuciones reales reproducibles con verificación exacta de salida (`python3 benchmarks/run_benchmarks.py`).

## Entorno de Medición

- **Hardware / SO:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** `v0.1.0` (`--release`), medido en sus **dos backends oficiales**:
  - `wasm32-wasi` (sandbox *Default Deny* ejecutado en `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` sobre `#![no_std]` `velo-rt-decimal`)
- **Referencias:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Metodología:** 1 corrida de *warmup* + 5 corridas cronometradas (*wall-clock* incluyendo arranque de proceso), verificando salida idéntica en todos los lenguajes.

## Compilación y Tamaño de Binarios VELO

| Programa | WASM (`velo build`) | LLVM Nativo (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `4,891 bytes` (~5 KB) | `97.20 ms` · Mach-O `arm64` estático (`1.52 MB` con runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `10.08 ms` · `4,997 bytes` | `79.36 ms` · Mach-O `arm64` |
| `benchmarks/decimal_rounding/bench.velo` | `8.00 ms` · `5,008 bytes` | `78.65 ms` · Mach-O `arm64` |

---

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, salida exacta: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | **79.78** | 79.64 | 81.63 | `1.00×` |
| C (Apple `clang -O3`) | **80.89** | 79.61 | 81.12 | `1.01×` |
| **VELO (LLVM Nativo `--target native`)** | **81.46** | 80.24 | 82.10 | **`1.02×`** |
| **VELO (WASM/WASI + Wasmtime)** | **95.50** | 94.44 | 95.90 | **`1.20×`** |
| Bun 1.4.4 (JSC JIT) | 671.86 | 669.55 | 941.99 | `8.42×` |
| Python 3.12 (CPython) | 1614.46 | 1602.89 | 1817.57 | `20.24×` |
| Node.js v24 (V8 JIT) | 2921.26 | 2893.96 | 3059.70 | `36.62×` |

---

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, salida exacta: `14755605.0000`)

*Cero `Float64`. C, Bun y Node usan escala fija manual (`10^4`) sin detección automática de overflow; Python y VELO ejecutan aritmética decimal exacta general (38 dígitos en VELO).*

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | **6.44** | 6.15 | 9.36 | `1.00×` |
| **VELO (WASM/WASI, `Decimal` nativo 128b)** | **9.35** | 8.54 | 12.05 | **`1.45×`** |
| **VELO (LLVM Nativo `--target native`)** | **9.60** | 7.30 | 13.92 | **`1.49×`** |
| Bun 1.4.4 (`BigInt` escala fija manual) | 12.09 | 11.43 | 12.47 | `1.88×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 31.67 | 29.25 | 32.33 | `4.92×` |
| Node.js v24 (`BigInt` escala fija manual) | 90.24 | 85.86 | 135.97 | `14.01×` |

---

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, salida exacta: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| **VELO (LLVM Nativo `--target native`)** | **5.51** | 4.40 | 9.56 | **`1.00×`** |
| **VELO (WASM/WASI, `div_round HALF_EVEN`)** | **6.92** | 6.30 | 7.71 | **`1.26×`** |
| Bun 1.4.4 (`BigInt` `HALF_EVEN` manual) | 10.69 | 10.12 | 11.33 | `1.94×` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 29.75 | 28.70 | 30.73 | `5.40×` |
| Node.js v24 (`BigInt` `HALF_EVEN` manual) | 89.86 | 89.12 | 93.64 | `16.31×` |

---

## Evolución Acumulada (Antes de Optimizaciones → Multi-Backend)

| Benchmark | VELO WASM Inicial | VELO WASM Optimizado | VELO LLVM Nativo |
|---|---:|---:|---:|
| Bucle entero `i64` (20M) | `93.88 ms` | `95.50 ms` | **`81.46 ms`** (`1.02×` de Rust/C) |
| Contabilidad decimal (50k tx) | `237.44 ms` | **`9.35 ms`** | **`9.60 ms`** (mín `7.30 ms`) |
| División `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | `6.92 ms` | **`5.51 ms`** (`1.00×`, #1) |
