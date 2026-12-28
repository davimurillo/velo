<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="200" />
</p>

# VELO — Benchmarks Reproducibles (`v0.2.0` — WASM/WASI + LLVM Nativo)

> 🌐 **Idioma / Language:** [English (`RESULTS.md`)](RESULTS.md) | **Español**
>
> **Principio (§2):** Toda cifra reportada proviene de ejecuciones reales reproducibles con verificación exacta de salida (`python3 benchmarks/run_benchmarks.py`).

## Entorno de Medición

- **Hardware / SO:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** **`v0.2.0`** (`--release`, `VELO_ABI_V0_2`), medido en sus **dos backends oficiales**:
  - `wasm32-wasi` (sandbox *Default Deny* ejecutado en `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` sobre `#![no_std]` `velo-rt-decimal`)
- **Referencias:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Metodología:** 1 corrida de *warmup* + 5 corridas cronometradas (*wall-clock* incluyendo arranque de proceso; arranque de Wasmtime mediana `7.03 ms`), verificando salida idéntica en todos los lenguajes.

## Compilación y Tamaño de Binarios (`v0.2.0`)

| Programa | WASM (`velo build`) | LLVM Nativo (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `5,501 bytes` (~5.5 KB) | `75.53 ms` · Mach-O `arm64` estático (`1.52 MB` con runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `9.45 ms` · `5,607 bytes` | `87.21 ms` · Mach-O `arm64` |
| `benchmarks/decimal_rounding/bench.velo` | `7.77 ms` · `5,618 bytes` | `93.18 ms` · Mach-O `arm64` |

---

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, salida exacta: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | **83.51** | 82.49 | 84.19 | `1.00×` |
| **VELO v0.2 (LLVM Nativo `--target native`)** | **84.12** | 83.06 | 85.99 | **`1.01×`** |
| C (Apple `clang -O3`) | **89.18** | 83.41 | 90.32 | `1.07×` |
| **VELO v0.2 (WASM/WASI + Wasmtime)** | **99.21** | 98.02 | 99.86 | **`1.19×`** |
| Bun 1.4.4 (JSC JIT) | 682.76 | 681.01 | 940.24 | `8.18×` |
| Python 3.12 (CPython) | 1616.79 | 1599.15 | 1677.68 | `19.36×` |
| Node.js v24 (V8 JIT) | 2955.45 | 2901.75 | 3354.66 | `35.39×` |

---

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, salida exacta: `14755605.0000`)

*Cero `Float64`. C, Bun y Node usan escala fija manual (`10^4`) sin detección automática de overflow; Python y VELO ejecutan aritmética decimal exacta general (38 dígitos en VELO).*

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | **6.99** | 5.30 | 9.98 | `1.00×` |
| **VELO v0.2 (WASM/WASI, `Decimal` nativo 128b)** | **8.26** | 7.37 | 11.67 | **`1.18×`** |
| **VELO v0.2 (LLVM Nativo `--target native`)** | **9.07** | 8.09 | 14.63 | **`1.30×`** |
| Bun 1.4.4 (`BigInt` escala fija manual) | 11.31 | 10.98 | 11.71 | `1.62×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 30.75 | 29.39 | 31.72 | `4.40×` |
| Node.js v24 (`BigInt` escala fija manual) | 121.27 | 87.88 | 124.55 | `17.36×` |

---

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, salida exacta: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| **VELO v0.2 (WASM/WASI, `div_round HALF_EVEN`)** | **7.69** | 7.10 | 8.62 | **`1.00×`** |
| **VELO v0.2 (LLVM Nativo `--target native`)** | **8.97** | 7.06 | 12.42 | **`1.17×`** |
| Bun 1.4.4 (`BigInt` `HALF_EVEN` manual) | 9.57 | 9.31 | 10.14 | `1.24×` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 28.44 | 28.10 | 28.99 | `3.70×` |
| Node.js v24 (`BigInt` `HALF_EVEN` manual) | 87.51 | 85.46 | 89.56 | `11.38×` |

---

## Evolución Acumulada (`v0.1` Inicial → `v0.2.0` Multi-Backend)

| Benchmark | VELO WASM Inicial (`v0.1`) | VELO `v0.2.0` WASM | VELO `v0.2.0` LLVM Nativo |
|---|---:|---:|---:|
| Bucle entero `i64` (20M) | `93.88 ms` | `99.21 ms` | **`84.12 ms`** (`1.01×` de Rust) |
| Contabilidad decimal (50k tx) | `237.44 ms` | **`8.26 ms`** (`1.18×` de C manual) | **`9.07 ms`** |
| División `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | **`7.69 ms`** (`1.00×`, #1) | **`8.97 ms`** (mín `7.06 ms`) |
