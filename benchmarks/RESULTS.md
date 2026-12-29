<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="200" />
</p>

# VELO — Reproducible Benchmarks (`v0.3.0` — WASM/WASI + LLVM Native)

> 🌐 **Language / Idioma:** **English** | [Español (`RESULTS.es.md`)](RESULTS.es.md)
>
> **Principle (§2):** Every figure below comes from reproducible executions with exact output verification (`python3 benchmarks/run_benchmarks.py`).

## Measurement Environment

- **Hardware / OS:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** **`v0.3.0`** (`--release`, `VELO_ABI_V0_3`), measured across **both official backends**:
  - `wasm32-wasi` (*Default Deny* sandbox executed via `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` over `#![no_std]` `velo-rt-decimal`)
- **Baselines:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Methodology:** 1 warmup run + 5 timed wall-clock runs (including process startup; Wasmtime startup median `5.99 ms`), asserting identical output across all languages.

## Compilation & Binary Sizes (`v0.3.0`)

| Program | WASM (`velo build`) | LLVM Native (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `8,950 bytes` (~8.9 KB) | `87.02 ms` · Static `arm64` Mach-O (`1.54 MB` with runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `10.29 ms` · `9,061 bytes` | `73.40 ms` · `arm64` Mach-O (`1.54 MB`) |
| `benchmarks/decimal_rounding/bench.velo` | `8.44 ms` · `9,072 bytes` | `72.49 ms` · `arm64` Mach-O (`1.54 MB`) |

---

## Benchmark 1 — `Int64` Integer Loop (20,000,000 iterations, exact output: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | **81.30** | 80.46 | 84.84 | `1.00×` |
| C (Apple `clang -O3`) | **81.37** | 79.55 | 82.24 | `1.00×` |
| **VELO v0.3 (LLVM Native `--target native`)** | **81.56** | 81.52 | 83.80 | **`1.00×`** |
| **VELO v0.3 (WASM/WASI + Wasmtime)** | **95.56** | 94.21 | 96.39 | **`1.18×`** |
| Bun 1.4.4 (JSC JIT) | 694.92 | 668.81 | 942.89 | `8.55×` |
| Python 3.12 (CPython) | 1595.16 | 1590.36 | 1670.28 | `19.62×` |
| Node.js v24 (V8 JIT) | 2974.13 | 2934.93 | 3200.12 | `36.58×` |

---

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, exact output: `14755605.0000`)

*Zero `Float64`. C, Bun, and Node use manual fixed scaling (`10^4`) without automatic overflow checks; Python and VELO perform general exact decimal arithmetic (38 digits in VELO).*

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| C (`-O3`, manual fixed-scale `__int128`) | **5.62** | 4.19 | 6.08 | `1.00×` |
| **VELO v0.3 (LLVM Native `--target native`)** | **9.50** | 7.72 | 10.03 | **`1.69×`** |
| **VELO v0.3 (WASM/WASI, native 128-bit `Decimal`)** | **9.73** | 7.86 | 10.88 | **`1.73×`** |
| Bun 1.4.4 (manual fixed-scale `BigInt`) | 11.20 | 10.52 | 11.58 | `1.99×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 28.07 | 27.62 | 28.62 | `4.99×` |
| Node.js v24 (manual fixed-scale `BigInt`) | 117.65 | 117.17 | 121.77 | `20.93×` |

---

## Benchmark 3 — Exact `/ 3` Division with Banker's Rounding `HALF_EVEN` (20,000 installments, exact output: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| **VELO v0.3 (WASM/WASI, `div_round HALF_EVEN`)** | **7.72** | 6.49 | 8.01 | **`1.00×`** |
| Bun 1.4.4 (manual `BigInt` `HALF_EVEN`) | 9.45 | 9.07 | 9.66 | `1.22×` |
| **VELO v0.3 (LLVM Native `--target native`)** | **9.83** | 6.29 | 12.53 | **`1.27×`** |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 27.75 | 27.14 | 29.29 | `3.59×` |
| Node.js v24 (manual `BigInt` `HALF_EVEN`) | 84.55 | 83.16 | 88.04 | `10.95×` |

---

## Cumulative Performance Progression (`v0.1` → `v0.2.0` → `v0.3.0`)

| Benchmark | Initial VELO WASM (`v0.1`) | VELO `v0.3.0` WASM | VELO `v0.3.0` LLVM Native |
|---|---:|---:|---:|
| `i64` loop (20M) | `93.88 ms` | `95.56 ms` (`1.18×`) | **`81.56 ms`** (`1.00×`, tied with Rust & C) |
| Decimal ledger (50k tx) | `237.44 ms` | **`9.73 ms`** (`1.73×` of manual C) | **`9.50 ms`** (`1.69×`) |
| `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | **`7.72 ms`** (`1.00×`, #1) | **`9.83 ms`** (min `6.29 ms`) |
