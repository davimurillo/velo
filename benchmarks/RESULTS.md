<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="200" />
</p>

# VELO — Reproducible Benchmarks (`v0.4.0` — WASM/WASI + LLVM Native)

> 🌐 **Language / Idioma:** **English** | [Español (`RESULTS.es.md`)](RESULTS.es.md)
>
> **Principle (§2):** Every figure below comes from reproducible executions with exact output verification (`python3 benchmarks/run_benchmarks.py`).

## Measurement Environment

- **Hardware / OS:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** **`v0.4.0`** (`--release`, `VELO_ABI_V0_4`), measured across **both official backends**:
  - `wasm32-wasi` (*Default Deny* sandbox executed via `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` over `#![no_std]` `velo-rt-decimal`)
- **Baselines:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Methodology:** 1 warmup run + 5 timed wall-clock runs (including process startup; Wasmtime startup median `6.10 ms`), asserting identical output across all languages.

## Compilation & Binary Sizes (`v0.4.0`)

| Program | WASM (`velo build`) | LLVM Native (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `10,587 bytes` (~10.6 KB) | `89.81 ms` · Static `arm64` Mach-O (`1.57 MB` with runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `9.18 ms` · `10,617 bytes` | `76.02 ms` · `arm64` Mach-O (`1.57 MB`) |
| `benchmarks/decimal_rounding/bench.velo` | `6.76 ms` · `10,628 bytes` | `71.53 ms` · `arm64` Mach-O (`1.57 MB`) |

---

## Benchmark 1 — `Int64` Integer Loop (20,000,000 iterations, exact output: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| C (Apple `clang -O3`) | **80.66** | 80.10 | 81.45 | `1.00×` |
| Rust (`rustc -O`) | **81.36** | 80.15 | 83.14 | `1.01×` |
| **VELO v0.4 (LLVM Native `--target native`)** | **82.73** | 80.54 | 84.81 | **`1.03×`** |
| **VELO v0.4 (WASM/WASI + Wasmtime)** | **102.04** | 100.97 | 113.26 | **`1.27×`** |
| Bun 1.4.4 (JSC JIT) | 670.47 | 667.53 | 943.53 | `8.31×` |
| Python 3.12 (CPython) | 1602.99 | 1588.92 | 1616.03 | `19.87×` |
| Node.js v24 (V8 JIT) | 2941.46 | 2925.66 | 3019.80 | `36.47×` |

---

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, exact output: `14755605.0000`)

*Zero `Float64`. C, Bun, and Node use manual fixed scaling (`10^4`) without automatic overflow checks; Python and VELO perform general exact decimal arithmetic (38 digits in VELO).*

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| C (`-O3`, manual fixed-scale `__int128`) | **4.35** | 3.32 | 5.24 | `1.00×` |
| **VELO v0.4 (LLVM Native `--target native`)** | **7.62** | 7.34 | 9.32 | **`1.75×`** |
| **VELO v0.4 (WASM/WASI, native 128-bit `Decimal`)** | **9.54** | 7.87 | 10.28 | **`2.19×`** |
| Bun 1.4.4 (manual fixed-scale `BigInt`) | 11.58 | 10.85 | 12.09 | `2.66×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 29.13 | 28.46 | 29.34 | `6.70×` |
| Node.js v24 (manual fixed-scale `BigInt`) | 118.62 | 84.56 | 145.69 | `27.28×` |

---

## Benchmark 3 — Exact `/ 3` Division with Banker's Rounding `HALF_EVEN` (20,000 installments, exact output: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| **VELO v0.4 (LLVM Native `--target native`)** | **6.14** | 5.26 | 6.95 | **`1.00×`** |
| **VELO v0.4 (WASM/WASI, `div_round HALF_EVEN`)** | **7.90** | 7.60 | 8.50 | **`1.29×`** |
| Bun 1.4.4 (manual `BigInt` `HALF_EVEN`) | 9.96 | 9.71 | 10.43 | `1.62×` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 27.77 | 26.54 | 28.32 | `4.52×` |
| Node.js v24 (manual `BigInt` `HALF_EVEN`) | 86.88 | 85.77 | 91.00 | `14.15×` |

---

## Cumulative Performance Progression (`v0.1` → `v0.3.0` → `v0.4.0`)

| Benchmark | Initial VELO WASM (`v0.1`) | VELO `v0.4.0` WASM | VELO `v0.4.0` LLVM Native |
|---|---:|---:|---:|
| `i64` loop (20M) | `93.88 ms` | `102.04 ms` (`1.27×`) | **`82.73 ms`** (`1.03×`, tied with C & Rust) |
| Decimal ledger (50k tx) | `237.44 ms` | **`9.54 ms`** (`2.19×` of manual C) | **`7.62 ms`** (`1.75×`, 3.8× faster than Python `libmpdec`) |
| `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | **`7.90 ms`** (`1.29×`, #2) | **`6.14 ms`** (`1.00×`, #1 overall) |
