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
- **Wasmtime Startup Baseline:** `264.08 ms` cold first-launch median in `run_benchmarks.py` (`wasmtime 52.0.1` launching freshly built `hello.wasm`).
- **Note on Exact Decimals:** Every VELO financial ledger and rounding calculation uses native 128-bit base-10 exact `Decimal` (`38` significant digits, zero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`, explicit currency domain separation).
- **Note on Blood & Rattle:** `benchmarks/run_benchmarks.py` includes auto-detected reference harnesses for [**Blood**](https://github.com/anomalyco/blood) (`benchmarks/*/bench.blood`) and [**Rattle**](https://github.com/anthropics/rattle) (`benchmarks/*/bench.rt`). On this `arm64 / macOS` machine, external compilers were not installed locally so **no estimated or synthetic numbers are fabricated** — both appear below with their verified execution/platform status (`N/A` on host) and architectural comparison.

## Binary Sizes & Compile Times (`velo 0.6.0 --release`)

| Program | WASM Size | WASM Compile Time | LLVM Native Size | LLVM Native Compile Time |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` (`~10.4 KB`) | `440.44 ms` | `1,928,936 B` | `94.31 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` (`~10.4 KB`) | `9.09 ms` | `1,928,952 B` | `74.89 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` (`~10.4 KB`) | `9.19 ms` | `1,928,976 B` | `75.81 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` (`~158.3 KB`) | `36.72 ms` | `2,021,224 B` | `451.00 ms` |
| `veloc/src/main.velo` (`veloc` Stages 1–2 Part 1) | `460,684 B` (`~449.9 KB`) | `126.6 ms` | `2,269,376 B` | `1576.4 ms` |

## Benchmark 1 — `Int64` Loop (20,000,000 iterations, expected: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`Apple clang -O3`) | 81.57 | 80.27 | 84.22 | 1.00x |
| Rust (`rustc -O`) | 81.71 | 80.45 | 83.53 | 1.00x |
| **VELO v0.6 (LLVM Native `--target native`)** | **82.58** | 81.97 | 85.04 | 1.01x |
| **VELO v0.6 (WASM/WASI + Wasmtime)** | **98.98** | 98.49 | 100.87 | 1.21x |
| Bun 1.4.4 (JSC JIT) | 664.79 | 658.85 | 941.66 | 8.15x |
| Python 3.12 (CPython) | 1614.47 | 1568.34 | 1636.84 | 19.79x |
| Node.js v24 (V8 JIT) | 2936.34 | 2920.06 | 3183.33 | 36.00x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *Not installed on host (macOS arm64 supported via optional install)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Unsupported on macOS `arm64` (requires Linux `x86-64` AVX2)* |

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, expected: `14755605.0000`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, manual fixed-scale `__int128`) | 3.42 | 2.66 | 9.20 | 1.00x |
| **VELO v0.6 (WASM/WASI, 128-bit Decimal)** | **7.92** | 7.08 | 8.25 | 2.32x |
| Bun 1.4.4 (manual `BigInt` fixed scale) | 10.61 | 10.24 | 11.31 | 3.10x |
| **VELO v0.6 (LLVM Native `--target native`)** | **22.72** | 20.33 | 30.77 | 6.64x |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 28.92 | 28.28 | 29.48 | 8.46x |
| Node.js v24 (manual `BigInt` fixed scale) | 120.45 | 116.21 | 169.92 | 35.23x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), manual `i128` fixed scale `bench.blood`) | N/A | N/A | N/A | *Not installed on host; no built-in base-10 `Decimal` literals* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), manual `i128` fixed scale `bench.rt`) | N/A | N/A | N/A | *Requires Linux `x86-64` AVX2; decimal proofs in `AnTT mathlib`, no native financial literals* |

## Benchmark 3 — Exact `/ 3` Division with `HALF_EVEN` Banker's Rounding (20,000 ops, expected: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.6 (WASM/WASI, `div_round HALF_EVEN`)** | **6.95** | 6.27 | 7.18 | **1.00x** |
| Bun 1.4.4 (manual `BigInt HALF_EVEN`) | 9.93 | 9.64 | 10.10 | 1.43x |
| **VELO v0.6 (LLVM Native `--target native`)** | **14.90** | 11.58 | 20.24 | 2.14x |
| Python 3.12 (`decimal.Decimal ROUND_HALF_EVEN`) | 29.12 | 28.10 | 36.63 | 4.19x |
| Node.js v24 (manual `BigInt HALF_EVEN`) | 89.89 | 89.40 | 91.73 | 12.93x |
| Blood / Rattle (C-like primitives only) | N/A | N/A | N/A | *No built-in `RoundingMode::HALF_EVEN` financial decimal engine in core syntax* |

## Benchmark 4 — Pure-VELO Post-Quantum Suite (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Expected deterministic SHA3-256 checksum: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`.
100% pure VELO (`std::sha3`, `std::crypto::pqc`, `std::crypto::pqc_dsa`, `std::crypto::aead`) with zero C FFI dependencies.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.6 Pure (LLVM Native `--target native`)** | **24.95** | 24.25 | 25.82 | **1.00x** |
| **VELO v0.6 Pure (WASM/WASI + Wasmtime)** | **27.02** | 26.86 | 28.15 | 1.08x |

## Benchmark 5 — `veloc` Stage-1 Self-Hosting Compiler (`veloc v0.6` in pure VELO)

Full end-to-end lexing, parsing, AST construction, type inference, exact decimal validation, mutability verification, and Default-Deny effect analysis executed by compiled `veloc` binaries (`veloc/src/main.velo`). Both backends emit bit-for-bit identical RFC 8259 JSON.

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo` (210 exprs, 20 exact decimals)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.6 (LLVM Native `--target native`)** | **7.31** | 7.05 | 8.16 | **1.00x** |
| **veloc v0.6 (WASM/WASI + Wasmtime)** | **9.96** | 9.58 | 10.39 | 1.36x |

### 5b — Self-Checking `veloc/src/checker.velo` (52 functions, 7,423 expressions, 0 errors)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.6 (WASM/WASI + Wasmtime)** | **41.57** | 41.02 | 41.75 | **1.00x** |
| **veloc v0.6 (LLVM Native `--target native`)** | **42.03** | 41.86 | 42.43 | 1.01x |

---

## Comparison & Host Availability Matrix: VELO vs Blood (`anomalyco/blood`) vs Rattle (`anthropics/rattle`)

Why Blood and Rattle show `N/A` timings on this `arm64 / macOS` workstation and how their designs compare factually:

| Criterion | **VELO** (`v0.6.0` + `veloc` M30) | **Blood** ([`anomalyco/blood`](https://github.com/anomalyco/blood)) | **Rattle** ([`anthropics/rattle`](https://github.com/anthropics/rattle)) |
|---|---|---|---|
| **Maturity & Stability** | Versioned ABI (`VELO_ABI_V0_4`), zero 3rd-party Rust crates, `166` workspace checks (`AT-01..AT-37`) | Early pre-alpha (`v0.0.x`), no pre-1.0 backwards compatibility guarantee | Experimental research preview by Anthropic |
| **Apple Silicon (`macOS arm64`) Support** | **Verified natively** (LLVM Native + Wasmtime) | Supported (macOS 15+ arm64 / Linux; not pre-installed here) | **Not supported** upstream — requires **x86-64 Linux + AVX2**, 16–32 GiB RAM, ~10 GB disk, Bazelisk & 4–6h bootstrap |
| **Native Financial `Decimal` (`0.1 + 0.2 == 0.3`)** | **First-class compiler/IR/runtime** (128-bit base-10, 6 rounding modes, `Money<C>`, zero `Float64`) | No (standard `i128`/`f64`; manual fixed-scale integer math in `bench.blood`) | No built-in currency literals (standard Rust-like ints; proof tactics in `AnTT mathlib`) |
| **Memory & Safety Model** | Ownership + CFG/NLL borrowing without GC; explicit `VELO SYSTEMS` `unsafe` | Value semantics + lexical ownership & inferred borrows without lifetime annotations | Rust-like safety + dependent-type formal proofs (`requires`/`ensures`/`#[total]`) via `AnTT` |
| **Effect / Capability Security** | Default-Deny static effects (`E0501`) + runtime flags (`--allow-fs`, `--allow-env`, `--allow-random`) | Typed `needs {}` / `fails {}` effects checked at compile time | Open design area in docs for syscalls/threads; focus on functional machine-code proofs |
| **Built-in Post-Quantum Crypto** | **Yes** (`ML-KEM-768`, `ML-DSA-65`, `ChaCha20-Poly1305`, `SHA-3`, OpenSSL 3.6.2 verified) | Unaudited crypto/TLS explicitly warned against production use | General verification research; not crypto-focused |
| **How to measure locally** | Included in this repo | Install from `anomalyco/blood` (`~/.blood/bin/blood`), then re-run `python3 benchmarks/run_benchmarks.py` | Run on an x86-64 AVX2 Linux host with `rattle` installed and re-run `python3 benchmarks/run_benchmarks.py` |
