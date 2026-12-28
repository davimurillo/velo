<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="200" />
</p>

# VELO — Reproducible Benchmarks (`v0.2.0` — WASM/WASI + LLVM Native)

> 🌐 **Language / Idioma:** **English** | [Español (`RESULTS.es.md`)](RESULTS.es.md)
>
> **Principle (§2):** Every figure below comes from reproducible executions with exact output verification (`python3 benchmarks/run_benchmarks.py`).

## Measurement Environment

- **Hardware / OS:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** **`v0.2.0`** (`--release`, `VELO_ABI_V0_2`), measured across **both official backends**:
  - `wasm32-wasi` (*Default Deny* sandbox executed via `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` over `#![no_std]` `velo-rt-decimal`)
- **Baselines:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Methodology:** 1 warmup run + 5 timed wall-clock runs (including process startup; Wasmtime startup median `7.03 ms`), asserting identical output across all languages.

## Compilation & Binary Sizes (`v0.2.0`)

| Program | WASM (`velo build`) | LLVM Native (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `5,501 bytes` (~5.5 KB) | `75.53 ms` · Static `arm64` Mach-O (`1.52 MB` with runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `9.45 ms` · `5,607 bytes` | `87.21 ms` · `arm64` Mach-O |
| `benchmarks/decimal_rounding/bench.velo` | `7.77 ms` · `5,618 bytes` | `93.18 ms` · `arm64` Mach-O |

---

## Benchmark 1 — `Int64` Integer Loop (20,000,000 iterations, exact output: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | **83.51** | 82.49 | 84.19 | `1.00×` |
| **VELO v0.2 (LLVM Native `--target native`)** | **84.12** | 83.06 | 85.99 | **`1.01×`** |
| C (Apple `clang -O3`) | **89.18** | 83.41 | 90.32 | `1.07×` |
| **VELO v0.2 (WASM/WASI + Wasmtime)** | **99.21** | 98.02 | 99.86 | **`1.19×`** |
| Bun 1.4.4 (JSC JIT) | 682.76 | 681.01 | 940.24 | `8.18×` |
| Python 3.12 (CPython) | 1616.79 | 1599.15 | 1677.68 | `19.36×` |
| Node.js v24 (V8 JIT) | 2955.45 | 2901.75 | 3354.66 | `35.39×` |

---

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, exact output: `14755605.0000`)

*Zero `Float64`. C, Bun, and Node use manual fixed scaling (`10^4`) without automatic overflow checks; Python and VELO perform general exact decimal arithmetic (38 digits in VELO).*

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| C (`-O3`, manual fixed-scale `__int128`) | **6.99** | 5.30 | 9.98 | `1.00×` |
| **VELO v0.2 (WASM/WASI, native 128-bit `Decimal`)** | **8.26** | 7.37 | 11.67 | **`1.18×`** |
| **VELO v0.2 (LLVM Native `--target native`)** | **9.07** | 8.09 | 14.63 | **`1.30×`** |
| Bun 1.4.4 (manual fixed-scale `BigInt`) | 11.31 | 10.98 | 11.71 | `1.62×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 30.75 | 29.39 | 31.72 | `4.40×` |
| Node.js v24 (manual fixed-scale `BigInt`) | 121.27 | 87.88 | 124.55 | `17.36×` |

---

## Benchmark 3 — Exact `/ 3` Division with Banker's Rounding `HALF_EVEN` (20,000 installments, exact output: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| **VELO v0.2 (WASM/WASI, `div_round HALF_EVEN`)** | **7.69** | 7.10 | 8.62 | **`1.00×`** |
| **VELO v0.2 (LLVM Native `--target native`)** | **8.97** | 7.06 | 12.42 | **`1.17×`** |
| Bun 1.4.4 (manual `BigInt` `HALF_EVEN`) | 9.57 | 9.31 | 10.14 | `1.24×` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 28.44 | 28.10 | 28.99 | `3.70×` |
| Node.js v24 (manual `BigInt` `HALF_EVEN`) | 87.51 | 85.46 | 89.56 | `11.38×` |

---

## Cumulative Performance Progression (`v0.1` Initial → `v0.2.0` Multi-Backend)

| Benchmark | Initial VELO WASM (`v0.1`) | VELO `v0.2.0` WASM | VELO `v0.2.0` LLVM Native |
|---|---:|---:|---:|
| `i64` loop (20M) | `93.88 ms` | `99.21 ms` | **`84.12 ms`** (`1.01×` of Rust) |
| Decimal ledger (50k tx) | `237.44 ms` | **`8.26 ms`** (`1.18×` of manual C) | **`9.07 ms`** |
| `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | **`7.69 ms`** (`1.00×`, #1) | **`8.97 ms`** (min `7.06 ms`) |
