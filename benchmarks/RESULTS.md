<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="200" />
</p>

# VELO — Reproducible Benchmarks (`v0.5.0` — WASM/WASI + LLVM Native + Pure-VELO PQC)

> 🌐 **Language / Idioma:** **English** | [Español (`RESULTS.es.md`)](RESULTS.es.md)
>
> **Principle (§2):** Every figure below comes from reproducible executions with exact output verification (`python3 benchmarks/run_benchmarks.py`).

## Measurement Environment

- **Hardware / OS:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** **`v0.5.0`** (`--release`, `VELO_ABI_V0_4`), measured across **both official backends**:
  - `wasm32-wasi` (*Default Deny* sandbox executed via `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` over `#![no_std]` `velo-rt-decimal`)
- **Baselines:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Methodology:** 1 warmup run + 5 timed wall-clock runs (including process startup; Wasmtime startup median `6.63 ms`), asserting identical output across all languages.

## Compilation & Binary Sizes (`v0.5.0`)

| Program | WASM (`velo build`) | LLVM Native (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `10,587 bytes` (~10.6 KB) | `83.20 ms` · Static `arm64` Mach-O (`1.57 MB` with runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `9.43 ms` · `10,617 bytes` | `78.00 ms` · `arm64` Mach-O (`1.57 MB`) |
| `benchmarks/decimal_rounding/bench.velo` | `8.39 ms` · `10,628 bytes` | `83.41 ms` · `arm64` Mach-O (`1.57 MB`) |
| `benchmarks/pqc_suite/bench.velo` *(full FIPS 202+203+204 + RFC 8439)* | `32.35 ms` · `161,755 bytes` (~158 KB) | `511.26 ms` · `arm64` Mach-O (`1.66 MB`) |

---

## Benchmark 1 — `Int64` Integer Loop (20,000,000 iterations, exact output: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| C (Apple `clang -O3`) | **82.37** | 81.27 | 83.49 | `1.00×` |
| Rust (`rustc -O`) | **83.00** | 82.45 | 83.38 | `1.01×` |
| **VELO v0.5 (LLVM Native `--target native`)** | **84.16** | 81.92 | 85.79 | **`1.02×`** |
| **VELO v0.5 (WASM/WASI + Wasmtime)** | **104.03** | 102.85 | 104.67 | **`1.26×`** |
| Bun 1.4.4 (JSC JIT) | 687.55 | 676.46 | 690.90 | `8.35×` |
| Python 3.12 (CPython) | 1621.14 | 1608.17 | 1655.48 | `19.68×` |
| Node.js v24 (V8 JIT) | 3036.74 | 2998.26 | 3151.33 | `36.87×` |

---

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, exact output: `14755605.0000`)

*Zero `Float64`. C, Bun, and Node use manual fixed scaling (`10^4`) without automatic overflow checks; Python and VELO perform general exact decimal arithmetic (38 digits in VELO).*

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| C (`-O3`, manual fixed-scale `__int128`) | **5.61** | 4.24 | 8.21 | `1.00×` |
| **VELO v0.5 (WASM/WASI, native 128-bit `Decimal`)** | **9.33** | 7.78 | 10.10 | **`1.66×`** |
| **VELO v0.5 (LLVM Native `--target native`)** | **12.07** | 9.43 | 15.91 | **`2.15×`** |
| Bun 1.4.4 (manual fixed-scale `BigInt`) | 12.86 | 12.05 | 32.83 | `2.29×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 30.15 | 29.65 | 31.33 | `5.38×` |
| Node.js v24 (manual fixed-scale `BigInt`) | 92.07 | 91.53 | 148.71 | `16.43×` |

---

## Benchmark 3 — Exact `/ 3` Division with Banker's Rounding `HALF_EVEN` (20,000 installments, exact output: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| **VELO v0.5 (LLVM Native `--target native`)** | **8.21** | 6.45 | 9.72 | **`1.00×`** |
| **VELO v0.5 (WASM/WASI, `div_round HALF_EVEN`)** | **8.97** | 8.43 | 15.61 | **`1.09×`** |
| Bun 1.4.4 (manual `BigInt` `HALF_EVEN`) | 10.84 | 10.39 | 11.25 | `1.32×` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 29.69 | 28.09 | 34.43 | `3.62×` |
| Node.js v24 (manual `BigInt` `HALF_EVEN`) | 94.86 | 91.79 | 97.20 | `11.55×` |

---

## Benchmark 4 — Pure-VELO Post-Quantum Suite (`ML-KEM-768` + `ChaCha20-Poly1305` 1 KB + `ML-DSA-65`)

*Full end-to-end execution of NIST FIPS 203 `ML-KEM-768` (KeyGen + `VPQ\x01` Seal + Open over 1 KB RFC 8439 `ChaCha20-Poly1305`) + NIST FIPS 204 `ML-DSA-65` (KeyGen + Sign + Verify) + `SHA3-256` checksum (`09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`), written 100% in pure portable VELO with zero C/SIMD assembly.*

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative |
|---|---:|---:|---:|---:|
| **VELO v0.5 Pure (LLVM Native `--target native`)** | **14.15** | 10.69 | 17.86 | **`1.00×`** |
| **VELO v0.5 Pure (WASM/WASI + Wasmtime)** | **29.48** | 28.99 | 30.57 | **`2.08×`** |

---

## Cumulative Performance Progression (`v0.1` → `v0.4.0` → `v0.5.0`)

| Benchmark | Initial VELO WASM (`v0.1`) | VELO `v0.5.0` WASM | VELO `v0.5.0` LLVM Native |
|---|---:|---:|---:|
| `i64` loop (20M) | `93.88 ms` | `104.03 ms` (`1.26×`) | **`84.16 ms`** (`1.02×`, tied with C & Rust) |
| Decimal ledger (50k tx) | `237.44 ms` | **`9.33 ms`** (`1.66×` of manual C) | **`12.07 ms`** (`2.15×`, 2.5× faster than Python `libmpdec`) |
| `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | **`8.97 ms`** (`1.09×`, #2) | **`8.21 ms`** (`1.00×`, #1 overall) |
| Full PQC suite (KEM + AEAD + DSA) | *N/A* | **`29.48 ms`** (~158 KB `.wasm`) | **`14.15 ms`** (100% pure VELO, 0 C deps) |
