# VELO `v0.8.0-dev` Reproducible Benchmarks (`feature/VELO-08` branch; baseline `v0.7.0`)

*Idioma: English | [Español](./RESULTS.es.md)*

All numbers below are reproducible on this workspace via:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon), `wasmtime 52.0.1`.
- **Methodology:** 1 warmup run + **11** timed end-to-end process runs per row (minimum, median and maximum wall-clock milliseconds; `v0.7.0` used 5). The rows of each table run **interleaved, round by round**, so background load affects every implementation alike. Every row verifies its exact expected output before it is timed. Few-millisecond rows are dominated by process start-up (~3 ms for a minimal native binary) and have noisy maxima: the median is the reference figure.
- **Wasmtime Startup Baseline:** `7.09 ms` median (`wasmtime run hello.wasm`).
- **Note on Exact Decimals:** Every VELO financial calculation uses native 128-bit base-10 exact `Decimal` (`38` significant digits, zero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`). The C and Rust references use **manual fixed scale** (`__int128`/`i128` with the scale known at compile time), with no scale-overflow checks and no dynamic scale alignment.
- **Note on Blood & Rattle:** `benchmarks/run_benchmarks.py` includes auto-detected reference harnesses for [**Blood**](https://github.com/anomalyco/blood) and [**Rattle**](https://github.com/anthropics/rattle). They are not installed on this host and **no synthetic numbers are fabricated** (`N/A`).

### What changed since `v0.7.0` (`VELO-SPEC-039`)

- **Inline native `Decimal` engine:** the LLVM backend emits inline fast paths for `+`, `-`, `*`, comparisons and `div_round` (operands that fit in 64 bits) plus **scale-specialized variants** when the compiler infers each operand's scale (for `div_round` with a constant target scale the shift is constant and LLVM turns division by a constant into multiplications); every other case calls the same exact engine as before, so results do not change. Benchmark 2 (native) moves from `8.34 ms` to `2.90 ms` (C `3.81 ms`, Rust `3.22 ms`); Benchmark 3 from `6.50 ms` to `2.96 ms`; Benchmark 2b (5M operations) from `187 ms` and Benchmark 3b (2M installments) from `62.8 ms` (both measured with the `v0.7.0` compiler on this host) to `7.71 ms` and `7.75 ms` (C `3.50`/`8.62 ms`, Rust `6.06`/`10.75 ms`). **The 50k/20k rows are dominated by process start-up** (~3 ms); the reliable comparison with C and Rust is Benchmarks 2b/3b.
- **`~47x` smaller native binaries and C-level start-up:** linking uses `-dead_strip` (macOS) / `--gc-sections` (Linux), and the native runtime no longer pulls in the Rust standard library's panic/backtrace machinery (direct `write(2)` output, `panic = "abort"`, no panicking indexing in the `Decimal` engine and, on macOS, 128-bit division from libSystem): `1,569,448 B` → `33,656 B` for the integer loop; a `hello world` starts as fast as its C equivalent (previously `~0.25 ms` slower).
- **Unboxed `Decimal` with deoptimization:** functions with scale-inferred `Decimal` arithmetic are compiled twice. In the fast copy those values are `i128` integers at their fixed scale, with one range check per operation, and LLVM optimizes the loop as integer arithmetic. When a value approaches the 38-digit limit, execution moves to the generic copy and re-executes the operation on the exact engine, so results do not change. Benchmark 2b: `15.06 ms` → `7.71 ms`.
- **Inline `Vec` and slice access:** every element read or write used to be a runtime call; the compiler now emits it inline with the same bounds check (`status 9` when out of range). Native post-quantum suite: `8.91 ms` → `5.94 ms` (OpenSSL `6.28 ms`); native `veloc` checks `checker.velo` in `43.11 ms` (was `56.29 ms`).
- **New C and Rust references** in Benchmarks 2 and 3, plus **scaled Benchmarks 2b/3b** so start-up no longer hides the per-operation cost.
- **C reference for the post-quantum suite (Benchmark 4):** OpenSSL prints the same checksum as VELO; native VELO `5.94 ms` vs C/OpenSSL `6.28 ms`.
- **Cost of M35 (`VELO-SPEC-038`):** `veloc check` now also lowers to IR and runs the ownership checker. With `v0.7.0`, Benchmark 5b measured `24.81 ms` and the native bootstrap (Benchmark 6) `360.17 ms`; after M35 they rose to `56.29 ms` and `440.79 ms`, and inline element access brought them to `43.11 ms` and `347.57 ms`.
- **History:** from `v0.6` to `v0.7.0`, native Benchmark 2 went from `22.72 ms` to `8.34 ms` and Benchmark 3 from `14.90 ms` to `6.50 ms`; `veloc` grew from Stages 1–2 Part 1 (`460,684 B`) to the full language (`1,030,502 B` in `v0.7.0`).

## `v0.9.0-dev` update — unboxed `Decimal` in WASM (`VELO-SPEC-041`)

| Benchmark (WASM/WASI) | Operations | `v0.8.0` | `v0.9.0-dev` | Peak memory |
|---|---:|---:|---:|---:|
| 2b | 5,000,000 tx | 195.20 ms | **22.82 ms** | 489 MB → 9 MB |
| 3b | 2,000,000 | 82.29 ms | **12.64 ms** | 185 MB → 9 MB |
| 2 | 50,000 tx | 8.45 ms | **6.58 ms** | — |
| 3 | 20,000 | 7.11 ms | **5.91 ms** | — |

Medians of 11 interleaved runs on the same host, including Wasmtime start-up (`7.09 ms` in the `v0.8.0` run, `5.72 ms` in this one), which dominates the 50k/20k rows. Peak memory is the whole `wasmtime` process. A 30,000,000-iteration ledger, which used to exhaust the module's memory and abort, now finishes in `~0.11 s`. In the same run native VELO measured `7.78 ms` (2b) and `7.32 ms` (3b). The tables below are the published `v0.8.0` run.

## Binary Sizes & Compile Times

| Program | WASM Size | WASM Compile Time | LLVM Native Size | LLVM Native Compile Time |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` | `155.37 ms` | `33,656 B` | `69.71 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` | `8.87 ms` | `34,744 B` | `83.10 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` | `9.10 ms` | `34,976 B` | `80.22 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` | `33.09 ms` | `553,672 B` | `659.18 ms` |
| `veloc/src/main.velo` (complete `veloc`, 17 modules) | `1,144,677 B` | `353.1 ms` | `1,767,568 B` | `6250.5 ms` |

## Benchmark 1 — `Int64` Loop (20,000,000 iterations, expected: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 80.33 | 79.30 | 84.59 | 1.00x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **80.87** | 78.98 | 85.21 | 1.01x |
| C (`Apple clang -O3`) | 82.66 | 80.58 | 127.66 | 1.03x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **103.58** | 102.71 | 105.84 | 1.29x |
| Bun 1.4.4 (JSC JIT) | 679.21 | 673.32 | 726.23 | 8.45x |
| Python 3.12 (CPython) | 1584.27 | 1575.40 | 1604.04 | 19.72x |
| Node.js v24 (V8 JIT) | 2913.63 | 2889.71 | 2990.05 | 36.27x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *Not installed on host (macOS arm64 supported via optional install)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Unsupported on macOS `arm64` (requires Linux `x86-64` AVX2)* |

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, expected: `14755605.0000`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **2.90** | 2.43 | 4.14 | 1.00x |
| Rust (`rustc -O`, `i128` manual fixed scale) | 3.22 | 2.81 | 5.08 | 1.11x |
| C (`-O3`, `__int128` manual fixed scale) | 3.81 | 3.38 | 5.66 | 1.31x |
| **VELO v0.8.0-dev (WASM/WASI, 128-bit Decimal)** | **8.45** | 7.95 | 9.60 | 2.91x |
| Bun 1.4.4 (BigInt manual fixed scale) | 11.07 | 10.83 | 11.62 | 3.82x |
| Python 3.12 (decimal.Decimal C libmpdec) | 27.56 | 26.90 | 37.53 | 9.50x |
| Node.js v24 (BigInt manual fixed scale) | 116.93 | 113.86 | 121.72 | 40.32x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), manual `i128` fixed scale `bench.blood`) | N/A | N/A | N/A | *Not installed on host; no built-in base-10 `Decimal` literals* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), manual `i128` fixed scale `bench.rt`) | N/A | N/A | N/A | *Requires Linux `x86-64` AVX2; decimal proofs in `AnTT mathlib`, no native financial literals* |

## Benchmark 2b — Scaled Decimal Ledger (5,000,000 tx)

Same program with `n = 5,000,000`. With the fixed scale known at compile time, `clang -O3` almost entirely folds the C loop (its time is essentially process start-up); VELO keeps a dynamic scale and verified exactness on every operation.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` manual fixed scale) | 3.50 | 3.32 | 4.63 | 1.00x |
| Rust (`rustc -O`, `i128` manual fixed scale) | 6.06 | 5.93 | 7.24 | 1.73x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **7.71** | 7.31 | 8.91 | 2.20x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **195.20** | 192.67 | 202.16 | 55.75x |

## Benchmark 3 — Exact `/ 3` Division with `HALF_EVEN` Banker's Rounding (20,000 ops, expected: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **2.96** | 2.48 | 4.32 | 1.00x |
| Rust (`rustc -O`, `i128` manual HALF_EVEN) | 3.46 | 2.97 | 5.55 | 1.17x |
| C (`-O3`, `__int128` manual HALF_EVEN) | 3.68 | 3.21 | 5.23 | 1.24x |
| **VELO v0.8.0-dev (WASM/WASI, div_round HALF_EVEN)** | **7.11** | 6.47 | 7.46 | 2.40x |
| Bun 1.4.4 (BigInt manual HALF_EVEN) | 10.40 | 10.02 | 10.78 | 3.51x |
| Python 3.12 (decimal.Decimal ROUND_HALF_EVEN) | 26.35 | 25.55 | 26.63 | 8.89x |
| Node.js v24 (BigInt manual HALF_EVEN) | 84.18 | 83.13 | 87.79 | 28.41x |
| Blood / Rattle (C/Rust-like primitives only) | N/A | N/A | N/A | *No built-in `RoundingMode::HALF_EVEN` financial decimal engine* |

## Benchmark 3b — Scaled `HALF_EVEN` Rounding (2,000,000 installments)

`div_round` has an inline fast path (64/128-bit division in registers and all 6 rounding modes); out-of-range cases still go to the exact engine.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **7.75** | 7.31 | 9.95 | 1.00x |
| C (`-O3`, `__int128` manual HALF_EVEN) | 8.62 | 8.32 | 9.56 | 1.11x |
| Rust (`rustc -O`, `i128` manual HALF_EVEN) | 10.75 | 10.43 | 13.72 | 1.39x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **82.29** | 81.00 | 83.83 | 10.62x |

## Benchmark 4 — Pure-VELO Post-Quantum Suite (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Expected deterministic SHA3-256 checksum: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`. The VELO version is 100% pure VELO with zero C FFI dependencies. The C reference (`benchmarks/pqc_suite/bench_openssl.c`) runs the same deterministic suite on OpenSSL (a production implementation with assembly-optimized routines) and prints **the same checksum**, cross-validating VELO's `VPQ\x01` envelope, ML-KEM-768 ciphertext and ML-DSA-65 signature against OpenSSL. Both timings include process start-up (~2.3–2.5 ms); OpenSSL's also includes loading its providers.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev Pure (LLVM Native `--target native`)** | **5.94** | 5.67 | 27.02 | 1.00x |
| C (`-O3`, OpenSSL 3.6.2 static libcrypto) | 6.28 | 5.26 | 8.75 | 1.06x |
| **VELO v0.8.0-dev Pure (WASM/WASI + Wasmtime)** | **27.70** | 27.37 | 50.29 | 4.67x |

## Benchmark 5 — `veloc` Self-Hosting Compiler Checker

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo`

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Native `--target native`) check sample** | **4.35** | 4.00 | 6.62 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check sample** | **14.45** | 13.99 | 19.48 | 3.32x |

### 5b — Self-Checking `veloc/src/checker.velo` (0 errors, includes ownership)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Native `--target native`) check checker.velo** | **43.11** | 42.84 | 43.90 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check checker.velo** | **161.63** | 159.74 | 164.51 | 3.75x |

## Benchmark 6 — Self-Hosting Bootstrap: Compiling `veloc/src/main.velo` to `.wasm`

Before timing, the runner builds the chain `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` plus an LLVM Native `veloc`, and **aborts unless `veloc2.wasm == veloc3.wasm == LLVM Native veloc output`** (`1,073,922 B`, bit-for-bit). Stage 0's `veloc1.wasm` is `1,144,677 B`.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) -> veloc1.wasm | 341.84 | 333.96 | 367.26 | 1.00x |
| **veloc v0.8.0-dev (LLVM Native `--target native`) -> .wasm** | **347.57** | 343.50 | 355.84 | 1.02x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) -> veloc3.wasm** | **1060.95** | 1047.35 | 1108.79 | 3.10x |

---

## Comparison & Host Availability Matrix: VELO vs Blood (`anomalyco/blood`) vs Rattle (`anthropics/rattle`)

Why Blood and Rattle show `N/A` timings on this `arm64 / macOS` workstation and how their designs compare factually:

| Criterion | **VELO** (`v0.7.0` + `veloc` completo) | **Blood** ([`anomalyco/blood`](https://github.com/anomalyco/blood)) | **Rattle** ([`anthropics/rattle`](https://github.com/anthropics/rattle)) |
|---|---|---|---|
| **Maturity & Stability** | Versioned ABI (`VELO_ABI_V0_4`), zero 3rd-party Rust crates, `182` workspace tests (`AT-01..AT-41`) | Early pre-alpha (`v0.0.x`), no pre-1.0 backwards compatibility guarantee | Experimental research preview by Anthropic |
| **Apple Silicon (`macOS arm64`) Support** | **Verified natively** (LLVM Native + Wasmtime) | Supported (macOS 15+ arm64 / Linux; not pre-installed here) | **Not supported** upstream — requires **x86-64 Linux + AVX2**, 16–32 GiB RAM, ~10 GB disk, Bazelisk & 4–6h bootstrap |
| **Native Financial `Decimal` (`0.1 + 0.2 == 0.3`)** | **First-class compiler/IR/runtime** (128-bit base-10, 6 rounding modes, `Money<C>`, zero `Float64`) | No (standard `i128`/`f64`; manual fixed-scale integer math in `bench.blood`) | No built-in currency literals (standard Rust-like ints; proof tactics in `AnTT mathlib`) |
| **Memory & Safety Model** | Ownership + CFG/NLL borrowing without GC; explicit `VELO SYSTEMS` `unsafe` | Value semantics + lexical ownership & inferred borrows without lifetime annotations | Rust-like safety + dependent-type formal proofs (`requires`/`ensures`/`#[total]`) via `AnTT` |
| **Effect / Capability Security** | Default-Deny static effects (`E0501`) + runtime flags (`--allow-fs`, `--allow-env`, `--allow-random`) | Typed `needs {}` / `fails {}` effects checked at compile time | Open design area in docs for syscalls/threads; focus on functional machine-code proofs |
| **Built-in Post-Quantum Crypto** | **Yes** (`ML-KEM-768`, `ML-DSA-65`, `ChaCha20-Poly1305`, `SHA-3`, OpenSSL 3.6.2 verified) | Unaudited crypto/TLS explicitly warned against production use | General verification research; not crypto-focused |
| **How to measure locally** | Included in this repo | Install from `anomalyco/blood` (`~/.blood/bin/blood`), then re-run `python3 benchmarks/run_benchmarks.py` | Run on an x86-64 AVX2 Linux host with `rattle` installed and re-run `python3 benchmarks/run_benchmarks.py` |
