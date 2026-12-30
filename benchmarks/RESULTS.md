# VELO `v0.6.0` Reproducible Benchmarks (`M29`)

*Idioma: English | [Español](./RESULTS.es.md)*

All numbers below are reproducible on this workspace via:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon)
- **Methodology:** 1 warmup run + 5 timed end-to-end process runs per row (minimum, median, and maximum wall-clock milliseconds).
- **Wasmtime Startup Baseline:** `7.27 ms` median (`wasmtime 52.0.1` launching a minimal VELO WASI binary).
- **Note on Exact Decimals:** Every VELO financial ledger and rounding calculation uses native 128-bit base-10 exact `Decimal` (`38` significant digits, zero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`, explicit currency domain separation).

## Binary Sizes & Compile Times (`velo 0.6.0 --release`)

| Program | WASM Size | WASM Compile Time | LLVM Native Size | LLVM Native Compile Time |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` (`~10.4 KB`) | `153.51 ms` | `1,928,936 B` | `93.89 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` (`~10.4 KB`) | `9.66 ms` | `1,928,952 B` | `85.86 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` (`~10.4 KB`) | `7.54 ms` | `1,928,976 B` | `79.79 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` (`~158.3 KB`) | `29.39 ms` | `2,021,224 B` | `475.09 ms` |
| `veloc/src/main.velo` (`veloc` Stage 1) | `260,724 B` (`~254.6 KB`) | `93.7 ms` | `2,091,024 B` | `892.0 ms` |

## Benchmark 1 — `Int64` Loop (20,000,000 iterations, expected: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.6 (LLVM Native `--target native`)** | **82.11** | 81.78 | 83.03 | **1.00x** |
| C (`Apple clang -O3`) | 82.46 | 81.48 | 83.68 | 1.00x |
| Rust (`rustc -O`) | 82.82 | 81.99 | 101.92 | 1.01x |
| **VELO v0.6 (WASM/WASI + Wasmtime)** | **102.77** | 102.39 | 103.41 | 1.25x |
| Bun 1.4.4 (JSC JIT) | 691.33 | 687.12 | 948.50 | 8.42x |
| Python 3.12 (CPython) | 1640.62 | 1596.68 | 1714.10 | 19.98x |
| Node.js v24 (V8 JIT) | 3024.80 | 2976.80 | 3233.90 | 36.84x |

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, expected: `14755605.0000`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, manual fixed-scale `__int128`) | 3.97 | 3.64 | 5.37 | 1.00x |
| **VELO v0.6 (WASM/WASI, 128-bit Decimal)** | **9.28** | 8.88 | 9.95 | 2.34x |
| Bun 1.4.4 (manual `BigInt` fixed scale) | 12.69 | 12.21 | 13.90 | 3.19x |
| **VELO v0.6 (LLVM Native `--target native`)** | **24.16** | 21.42 | 31.44 | 6.08x |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 30.73 | 30.51 | 31.69 | 7.74x |
| Node.js v24 (manual `BigInt` fixed scale) | 110.06 | 88.15 | 133.62 | 27.71x |

## Benchmark 3 — Exact `/ 3` Division with `HALF_EVEN` Banker's Rounding (20,000 ops, expected: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.6 (WASM/WASI, `div_round HALF_EVEN`)** | **7.68** | 7.31 | 11.38 | **1.00x** |
| Bun 1.4.4 (manual `BigInt HALF_EVEN`) | 11.84 | 11.40 | 12.14 | 1.54x |
| **VELO v0.6 (LLVM Native `--target native`)** | **13.74** | 12.28 | 17.48 | 1.79x |
| Python 3.12 (`decimal.Decimal ROUND_HALF_EVEN`) | 30.91 | 29.04 | 31.53 | 4.03x |
| Node.js v24 (manual `BigInt HALF_EVEN`) | 95.28 | 94.08 | 98.47 | 12.41x |

## Benchmark 4 — Pure-VELO Post-Quantum Suite (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Expected deterministic SHA3-256 checksum: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`.
100% pure VELO (`std::sha3`, `std::crypto::pqc`, `std::crypto::pqc_dsa`, `std::crypto::aead`) with zero C FFI dependencies.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.6 Pure (LLVM Native `--target native`)** | **26.28** | 25.15 | 42.45 | **1.00x** |
| **VELO v0.6 Pure (WASM/WASI + Wasmtime)** | **29.24** | 28.73 | 29.87 | 1.11x |

## Benchmark 5 — `veloc` Stage-1 Self-Hosting Compiler (`veloc v0.6` in pure VELO)

Full end-to-end lexing, parsing, AST construction, type inference, exact decimal validation, mutability verification, and Default-Deny effect analysis executed by compiled `veloc` binaries (`veloc/src/main.velo`). Both backends emit bit-for-bit identical RFC 8259 JSON.

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo` (210 exprs, 20 exact decimals)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.6 (LLVM Native `--target native`)** | **8.80** | 7.19 | 9.94 | **1.00x** |
| **veloc v0.6 (WASM/WASI + Wasmtime)** | **10.03** | 9.50 | 11.12 | 1.14x |

### 5b — Self-Checking `veloc/src/checker.velo` (52 functions, 7,295 expressions, 0 errors)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.6 (WASM/WASI + Wasmtime)** | **42.99** | 42.41 | 43.36 | **1.00x** |
| **veloc v0.6 (LLVM Native `--target native`)** | **43.38** | 43.15 | 44.05 | 1.01x |
