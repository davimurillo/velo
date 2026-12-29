<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="200" />
</p>

# VELO — Benchmarks Reproducibles (`v0.3.0` — WASM/WASI + LLVM Nativo)

> 🌐 **Idioma / Language:** [English (`RESULTS.md`)](RESULTS.md) | **Español**
>
> **Principio (§2):** Toda cifra reportada proviene de ejecuciones reales reproducibles con verificación exacta de salida (`python3 benchmarks/run_benchmarks.py`).

## Entorno de Medición

- **Hardware / SO:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** **`v0.3.0`** (`--release`, `VELO_ABI_V0_3`), medido en sus **dos backends oficiales**:
  - `wasm32-wasi` (sandbox *Default Deny* ejecutado en `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` sobre `#![no_std]` `velo-rt-decimal`)
- **Referencias:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Metodología:** 1 corrida de *warmup* + 5 corridas cronometradas (*wall-clock* incluyendo arranque de proceso; arranque de Wasmtime mediana `5.99 ms`), verificando salida idéntica en todos los lenguajes.

## Compilación y Tamaño de Binarios (`v0.3.0`)

| Programa | WASM (`velo build`) | LLVM Nativo (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `8,950 bytes` (~8.9 KB) | `87.02 ms` · Mach-O `arm64` estático (`1.54 MB` con runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `10.29 ms` · `9,061 bytes` | `73.40 ms` · Mach-O `arm64` (`1.54 MB`) |
| `benchmarks/decimal_rounding/bench.velo` | `8.44 ms` · `9,072 bytes` | `72.49 ms` · Mach-O `arm64` (`1.54 MB`) |

---

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, salida exacta: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | **81.30** | 80.46 | 84.84 | `1.00×` |
| C (Apple `clang -O3`) | **81.37** | 79.55 | 82.24 | `1.00×` |
| **VELO v0.3 (LLVM Nativo `--target native`)** | **81.56** | 81.52 | 83.80 | **`1.00×`** |
| **VELO v0.3 (WASM/WASI + Wasmtime)** | **95.56** | 94.21 | 96.39 | **`1.18×`** |
| Bun 1.4.4 (JSC JIT) | 694.92 | 668.81 | 942.89 | `8.55×` |
| Python 3.12 (CPython) | 1595.16 | 1590.36 | 1670.28 | `19.62×` |
| Node.js v24 (V8 JIT) | 2974.13 | 2934.93 | 3200.12 | `36.58×` |

---

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, salida exacta: `14755605.0000`)

*Cero `Float64`. C, Bun y Node usan escala fija manual (`10^4`) sin detección automática de overflow; Python y VELO ejecutan aritmética decimal exacta general (38 dígitos en VELO).*

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | **5.62** | 4.19 | 6.08 | `1.00×` |
| **VELO v0.3 (LLVM Nativo `--target native`)** | **9.50** | 7.72 | 10.03 | **`1.69×`** |
| **VELO v0.3 (WASM/WASI, `Decimal` nativo 128b)** | **9.73** | 7.86 | 10.88 | **`1.73×`** |
| Bun 1.4.4 (`BigInt` escala fija manual) | 11.20 | 10.52 | 11.58 | `1.99×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 28.07 | 27.62 | 28.62 | `4.99×` |
| Node.js v24 (`BigInt` escala fija manual) | 117.65 | 117.17 | 121.77 | `20.93×` |

---

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, salida exacta: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| **VELO v0.3 (WASM/WASI, `div_round HALF_EVEN`)** | **7.72** | 6.49 | 8.01 | **`1.00×`** |
| Bun 1.4.4 (`BigInt` `HALF_EVEN` manual) | 9.45 | 9.07 | 9.66 | `1.22×` |
| **VELO v0.3 (LLVM Nativo `--target native`)** | **9.83** | 6.29 | 12.53 | **`1.27×`** |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 27.75 | 27.14 | 29.29 | `3.59×` |
| Node.js v24 (`BigInt` `HALF_EVEN` manual) | 84.55 | 83.16 | 88.04 | `10.95×` |

---

## Evolución Acumulada (`v0.1` → `v0.2.0` → `v0.3.0`)

| Benchmark | VELO WASM Inicial (`v0.1`) | VELO `v0.3.0` WASM | VELO `v0.3.0` LLVM Nativo |
|---|---:|---:|---:|
| Bucle entero `i64` (20M) | `93.88 ms` | `95.56 ms` (`1.18×`) | **`81.56 ms`** (`1.00×`, empatado con Rust y C) |
| Contabilidad decimal (50k tx) | `237.44 ms` | **`9.73 ms`** (`1.73×` de C manual) | **`9.50 ms`** (`1.69×`) |
| División `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | **`7.72 ms`** (`1.00×`, #1) | **`9.83 ms`** (mín `6.29 ms`) |
