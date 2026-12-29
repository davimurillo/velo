<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="200" />
</p>

# VELO — Benchmarks Reproducibles (`v0.4.0` — WASM/WASI + LLVM Nativo)

> 🌐 **Idioma / Language:** [English (`RESULTS.md`)](RESULTS.md) | **Español**
>
> **Principio (§2):** Toda cifra reportada proviene de ejecuciones reales reproducibles con verificación exacta de salida (`python3 benchmarks/run_benchmarks.py`).

## Entorno de Medición

- **Hardware / SO:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** **`v0.4.0`** (`--release`, `VELO_ABI_V0_4`), medido en sus **dos backends oficiales**:
  - `wasm32-wasi` (sandbox *Default Deny* ejecutado en `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` sobre `#![no_std]` `velo-rt-decimal`)
- **Referencias:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Metodología:** 1 corrida de *warmup* + 5 corridas cronometradas (*wall-clock* incluyendo arranque de proceso; arranque de Wasmtime mediana `6.10 ms`), verificando salida idéntica en todos los lenguajes.

## Compilación y Tamaño de Binarios (`v0.4.0`)

| Programa | WASM (`velo build`) | LLVM Nativo (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `10,587 bytes` (~10.6 KB) | `89.81 ms` · Mach-O `arm64` estático (`1.57 MB` con runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `9.18 ms` · `10,617 bytes` | `76.02 ms` · Mach-O `arm64` (`1.57 MB`) |
| `benchmarks/decimal_rounding/bench.velo` | `6.76 ms` · `10,628 bytes` | `71.53 ms` · Mach-O `arm64` (`1.57 MB`) |

---

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, salida exacta: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (Apple `clang -O3`) | **80.66** | 80.10 | 81.45 | `1.00×` |
| Rust (`rustc -O`) | **81.36** | 80.15 | 83.14 | `1.01×` |
| **VELO v0.4 (LLVM Nativo `--target native`)** | **82.73** | 80.54 | 84.81 | **`1.03×`** |
| **VELO v0.4 (WASM/WASI + Wasmtime)** | **102.04** | 100.97 | 113.26 | **`1.27×`** |
| Bun 1.4.4 (JSC JIT) | 670.47 | 667.53 | 943.53 | `8.31×` |
| Python 3.12 (CPython) | 1602.99 | 1588.92 | 1616.03 | `19.87×` |
| Node.js v24 (V8 JIT) | 2941.46 | 2925.66 | 3019.80 | `36.47×` |

---

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, salida exacta: `14755605.0000`)

*Cero `Float64`. C, Bun y Node usan escala fija manual (`10^4`) sin detección automática de overflow; Python y VELO ejecutan aritmética decimal exacta general (38 dígitos en VELO).*

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | **4.35** | 3.32 | 5.24 | `1.00×` |
| **VELO v0.4 (LLVM Nativo `--target native`)** | **7.62** | 7.34 | 9.32 | **`1.75×`** |
| **VELO v0.4 (WASM/WASI, `Decimal` nativo 128b)** | **9.54** | 7.87 | 10.28 | **`2.19×`** |
| Bun 1.4.4 (`BigInt` escala fija manual) | 11.58 | 10.85 | 12.09 | `2.66×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 29.13 | 28.46 | 29.34 | `6.70×` |
| Node.js v24 (`BigInt` escala fija manual) | 118.62 | 84.56 | 145.69 | `27.28×` |

---

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, salida exacta: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| **VELO v0.4 (LLVM Nativo `--target native`)** | **6.14** | 5.26 | 6.95 | **`1.00×`** |
| **VELO v0.4 (WASM/WASI, `div_round HALF_EVEN`)** | **7.90** | 7.60 | 8.50 | **`1.29×`** |
| Bun 1.4.4 (`BigInt` `HALF_EVEN` manual) | 9.96 | 9.71 | 10.43 | `1.62×` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 27.77 | 26.54 | 28.32 | `4.52×` |
| Node.js v24 (`BigInt` `HALF_EVEN` manual) | 86.88 | 85.77 | 91.00 | `14.15×` |

---

## Evolución Acumulada (`v0.1` → `v0.3.0` → `v0.4.0`)

| Benchmark | VELO WASM Inicial (`v0.1`) | VELO `v0.4.0` WASM | VELO `v0.4.0` LLVM Nativo |
|---|---:|---:|---:|
| Bucle entero `i64` (20M) | `93.88 ms` | `102.04 ms` (`1.27×`) | **`82.73 ms`** (`1.03×`, al nivel de C y Rust) |
| Contabilidad decimal (50k tx) | `237.44 ms` | **`9.54 ms`** (`2.19×` de C manual) | **`7.62 ms`** (`1.75×`, 3.8× más rápido que Python `libmpdec`) |
| División `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | **`7.90 ms`** (`1.29×`, #2) | **`6.14 ms`** (`1.00×`, #1 absoluto) |
