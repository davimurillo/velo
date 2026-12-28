# VELO — Reproducible Benchmarks (WASM/WASI + LLVM Native)

> 🌐 **Language / Idioma:** **English** | [Español (`RESULTS.es.md`)](RESULTS.es.md)
>
> **Principle (§2):** Every figure below comes from reproducible executions with exact output verification (`python3 benchmarks/run_benchmarks.py`).

## Measurement Environment

- **Hardware / OS:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** `v0.1.0` (`--release`), measured across **both official backends**:
  - `wasm32-wasi` (*Default Deny* sandbox executed via `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` over `#![no_std]` `velo-rt-decimal`)
- **Baselines:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Methodology:** 1 warmup run + 5 timed wall-clock runs (including process startup), asserting identical output across all languages.

## Compilation & Binary Sizes

| Program | WASM (`velo build`) | LLVM Native (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `4,891 bytes` (~5 KB) | `97.20 ms` · Static `arm64` Mach-O (`1.52 MB` with runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `10.08 ms` · `4,997 bytes` | `79.36 ms` · `arm64` Mach-O |
| `benchmarks/decimal_rounding/bench.velo` | `8.00 ms` · `5,008 bytes` | `78.65 ms` · `arm64` Mach-O |

---

## Benchmark 1 — `Int64` Integer Loop (20,000,000 iterations, exact output: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | **79.78** | 79.64 | 81.63 | `1.00×` |
| C (Apple `clang -O3`) | **80.89** | 79.61 | 81.12 | `1.01×` |
| **VELO (LLVM Native `--target native`)** | **81.46** | 80.24 | 82.10 | **`1.02×`** |
| **VELO (WASM/WASI + Wasmtime)** | **95.50** | 94.44 | 95.90 | **`1.20×`** |
| Bun 1.4.4 (JSC JIT) | 671.86 | 669.55 | 941.99 | `8.42×` |
| Python 3.12 (CPython) | 1614.46 | 1602.89 | 1817.57 | `20.24×` |
| Node.js v24 (V8 JIT) | 2921.26 | 2893.96 | 3059.70 | `36.62×` |

---

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, exact output: `14755605.0000`)

*Zero `Float64`. C, Bun, and Node use manual fixed scaling (`10^4`) without automatic overflow checks; Python and VELO perform general exact decimal arithmetic (38 digits in VELO).*

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| C (`-O3`, manual fixed-scale `__int128`) | **6.44** | 6.15 | 9.36 | `1.00×` |
| **VELO (WASM/WASI, native 128-bit `Decimal`)** | **9.35** | 8.54 | 12.05 | **`1.45×`** |
| **VELO (LLVM Native `--target native`)** | **9.60** | 7.30 | 13.92 | **`1.49×`** |
| Bun 1.4.4 (manual fixed-scale `BigInt`) | 12.09 | 11.43 | 12.47 | `1.88×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 31.67 | 29.25 | 32.33 | `4.92×` |
| Node.js v24 (manual fixed-scale `BigInt`) | 90.24 | 85.86 | 135.97 | `14.01×` |

---

## Benchmark 3 — Exact `/ 3` Division with Banker's Rounding `HALF_EVEN` (20,000 installments, exact output: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| **VELO (LLVM Native `--target native`)** | **5.51** | 4.40 | 9.56 | **`1.00×`** |
| **VELO (WASM/WASI, `div_round HALF_EVEN`)** | **6.92** | 6.30 | 7.71 | **`1.26×`** |
| Bun 1.4.4 (manual `BigInt` `HALF_EVEN`) | 10.69 | 10.12 | 11.33 | `1.94×` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 29.75 | 28.70 | 30.73 | `5.40×` |
| Node.js v24 (manual `BigInt` `HALF_EVEN`) | 89.86 | 89.12 | 93.64 | `16.31×` |

---

## Cumulative Performance Progression (Pre-Optimization → Multi-Backend)

| Benchmark | Initial VELO WASM | Optimized VELO WASM | VELO LLVM Native |
|---|---:|---:|---:|
| `i64` loop (20M) | `93.88 ms` | `95.50 ms` | **`81.46 ms`** (`1.02×` of Rust/C) |
| Decimal ledger (50k tx) | `237.44 ms` | **`9.35 ms`** | **`9.60 ms`** (min `7.30 ms`) |
| `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | `6.92 ms` | **`5.51 ms`** (`1.00×`, #1) |
