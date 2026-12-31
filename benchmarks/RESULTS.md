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
- **Wasmtime Startup Baseline:** `5.35 ms` median (`wasmtime run hello.wasm`).
- **Note on Exact Decimals:** Every VELO financial calculation uses native 128-bit base-10 exact `Decimal` (`38` significant digits, zero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`). The C and Rust references use **manual fixed scale** (`__int128`/`i128` with the scale known at compile time), with no scale-overflow checks and no dynamic scale alignment.
- **Note on Blood & Rattle:** `benchmarks/run_benchmarks.py` includes auto-detected reference harnesses for [**Blood**](https://github.com/anomalyco/blood) and [**Rattle**](https://github.com/anthropics/rattle). They are not installed on this host and **no synthetic numbers are fabricated** (`N/A`).

### What changed since `v0.7.0` (`VELO-SPEC-039`)

- **Inline native `Decimal` engine:** the LLVM backend emits inline fast paths for `+`, `-`, `*`, comparisons and `div_round` (operands that fit in 64 bits) plus **scale-specialized variants** when the compiler infers each operand's scale (for `div_round` with a constant target scale the shift is constant and LLVM turns division by a constant into multiplications); every other case calls the same exact engine as before, so results do not change. Benchmark 2 (native) moves from `8.34 ms` to `3.14 ms` (C `3.92 ms`, Rust `3.50 ms`); Benchmark 3 from `6.50 ms` to `3.30 ms`; Benchmark 2b (5M operations) from `187 ms` and Benchmark 3b (2M installments) from `62.8 ms` (both measured with the `v0.7.0` compiler on this host) to `7.80 ms` and `7.69 ms` (C `3.73`/`8.80 ms`, Rust `6.62`/`10.61 ms`). **The 50k/20k rows are dominated by process start-up** (~3 ms); the reliable comparison with C and Rust is Benchmarks 2b/3b.
- **`~47x` smaller native binaries and C-level start-up:** linking uses `-dead_strip` (macOS) / `--gc-sections` (Linux), and the native runtime no longer pulls in the Rust standard library's panic/backtrace machinery (direct `write(2)` output, `panic = "abort"`, no panicking indexing in the `Decimal` engine and, on macOS, 128-bit division from libSystem): `1,569,448 B` → `33,656 B` for the integer loop; a `hello world` starts as fast as its C equivalent (previously `~0.25 ms` slower).
- **Unboxed `Decimal` with deoptimization:** functions with scale-inferred `Decimal` arithmetic are compiled twice. In the fast copy those values are `i128` integers at their fixed scale, with one range check per operation, and LLVM optimizes the loop as integer arithmetic. When a value approaches the 38-digit limit, execution moves to the generic copy and re-executes the operation on the exact engine, so results do not change. Benchmark 2b: `15.06 ms` → `7.80 ms`.
- **New C and Rust references** in Benchmarks 2 and 3, plus **scaled Benchmarks 2b/3b** so start-up no longer hides the per-operation cost.
- **C reference for the post-quantum suite (Benchmark 4):** OpenSSL prints the same checksum as VELO; native VELO `9.00 ms` vs C/OpenSSL `5.42 ms`.
- **Cost of M35 (`VELO-SPEC-038`):** `veloc check` now also lowers to IR and runs the ownership checker, so Benchmark 5b rises from `24.81 ms` to `56.29 ms`; the native bootstrap (Benchmark 6) rises from `360.17 ms` to `440.79 ms` because of the checker and its side tables. Reported as measured.
- **History:** from `v0.6` to `v0.7.0`, native Benchmark 2 went from `22.72 ms` to `8.34 ms` and Benchmark 3 from `14.90 ms` to `6.50 ms`; `veloc` grew from Stages 1–2 Part 1 (`460,684 B`) to the full language (`1,030,502 B` in `v0.7.0`).

## Binary Sizes & Compile Times

| Program | WASM Size | WASM Compile Time | LLVM Native Size | LLVM Native Compile Time |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` | `700.88 ms` | `33,656 B` | `79.00 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` | `15.13 ms` | `34,808 B` | `81.53 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` | `10.19 ms` | `35,024 B` | `79.50 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` | `42.44 ms` | `537,224 B` | `444.44 ms` |
| `veloc/src/main.velo` (complete `veloc`, 17 modules) | `1,144,677 B` | `338.9 ms` | `1,284,992 B` | `3713.9 ms` |

## Benchmark 1 — `Int64` Loop (20,000,000 iterations, expected: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 80.36 | 79.81 | 83.12 | 1.00x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **80.76** | 79.28 | 83.13 | 1.00x |
| C (`Apple clang -O3`) | 81.30 | 79.76 | 84.09 | 1.01x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **101.66** | 99.87 | 102.89 | 1.27x |
| Bun 1.4.4 (JSC JIT) | 674.94 | 655.37 | 682.55 | 8.40x |
| Python 3.12 (CPython) | 1593.79 | 1586.84 | 1613.19 | 19.83x |
| Node.js v24 (V8 JIT) | 2927.37 | 2920.50 | 2949.29 | 36.43x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *Not installed on host (macOS arm64 supported via optional install)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Unsupported on macOS `arm64` (requires Linux `x86-64` AVX2)* |

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, expected: `14755605.0000`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **3.14** | 2.58 | 4.32 | 1.00x |
| Rust (`rustc -O`, `i128` manual fixed scale) | 3.50 | 3.07 | 3.95 | 1.11x |
| C (`-O3`, `__int128` manual fixed scale) | 3.92 | 3.66 | 4.85 | 1.25x |
| **VELO v0.8.0-dev (WASM/WASI, 128-bit Decimal)** | **8.02** | 7.79 | 9.31 | 2.55x |
| Bun 1.4.4 (BigInt manual fixed scale) | 11.37 | 10.61 | 12.41 | 3.62x |
| Python 3.12 (decimal.Decimal C libmpdec) | 29.21 | 27.68 | 29.92 | 9.31x |
| Node.js v24 (BigInt manual fixed scale) | 119.21 | 87.01 | 125.54 | 37.97x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), manual `i128` fixed scale `bench.blood`) | N/A | N/A | N/A | *Not installed on host; no built-in base-10 `Decimal` literals* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), manual `i128` fixed scale `bench.rt`) | N/A | N/A | N/A | *Requires Linux `x86-64` AVX2; decimal proofs in `AnTT mathlib`, no native financial literals* |

## Benchmark 2b — Scaled Decimal Ledger (5,000,000 tx)

Same program with `n = 5,000,000`. With the fixed scale known at compile time, `clang -O3` almost entirely folds the C loop (its time is essentially process start-up); VELO keeps a dynamic scale and verified exactness on every operation.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` manual fixed scale) | 3.73 | 3.47 | 4.85 | 1.00x |
| Rust (`rustc -O`, `i128` manual fixed scale) | 6.62 | 6.08 | 8.19 | 1.78x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **7.80** | 7.28 | 41.78 | 2.09x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **197.85** | 191.82 | 202.66 | 53.05x |

## Benchmark 3 — Exact `/ 3` Division with `HALF_EVEN` Banker's Rounding (20,000 ops, expected: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **3.30** | 2.74 | 4.18 | 1.00x |
| Rust (`rustc -O`, `i128` manual HALF_EVEN) | 3.64 | 3.20 | 4.15 | 1.11x |
| C (`-O3`, `__int128` manual HALF_EVEN) | 3.98 | 3.78 | 4.82 | 1.21x |
| **VELO v0.8.0-dev (WASM/WASI, div_round HALF_EVEN)** | **6.89** | 6.21 | 7.55 | 2.09x |
| Bun 1.4.4 (BigInt manual HALF_EVEN) | 10.45 | 9.91 | 11.09 | 3.17x |
| Python 3.12 (decimal.Decimal ROUND_HALF_EVEN) | 28.79 | 26.81 | 29.70 | 8.74x |
| Node.js v24 (BigInt manual HALF_EVEN) | 91.78 | 87.38 | 95.07 | 27.85x |
| Blood / Rattle (C/Rust-like primitives only) | N/A | N/A | N/A | *No built-in `RoundingMode::HALF_EVEN` financial decimal engine* |

## Benchmark 3b — Scaled `HALF_EVEN` Rounding (2,000,000 installments)

`div_round` has an inline fast path (64/128-bit division in registers and all 6 rounding modes); out-of-range cases still go to the exact engine.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **7.69** | 7.23 | 9.75 | 1.00x |
| C (`-O3`, `__int128` manual HALF_EVEN) | 8.80 | 8.38 | 26.33 | 1.14x |
| Rust (`rustc -O`, `i128` manual HALF_EVEN) | 10.61 | 10.30 | 11.82 | 1.38x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **82.06** | 80.76 | 85.59 | 10.67x |

## Benchmark 4 — Pure-VELO Post-Quantum Suite (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Expected deterministic SHA3-256 checksum: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`. The VELO version is 100% pure VELO with zero C FFI dependencies. The C reference (`benchmarks/pqc_suite/bench_openssl.c`) runs the same deterministic suite on OpenSSL (a production implementation with assembly-optimized routines) and prints **the same checksum**, cross-validating VELO's `VPQ\x01` envelope, ML-KEM-768 ciphertext and ML-DSA-65 signature against OpenSSL. Both timings include process start-up (~2.3–2.5 ms); OpenSSL's also includes loading its providers.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, OpenSSL 3.6.2 static libcrypto) | 5.42 | 5.11 | 10.55 | 1.00x |
| **VELO v0.8.0-dev Pure (LLVM Native `--target native`)** | **9.00** | 8.84 | 26.93 | 1.66x |
| **VELO v0.8.0-dev Pure (WASM/WASI + Wasmtime)** | **27.08** | 26.51 | 48.33 | 4.99x |

## Benchmark 5 — `veloc` Self-Hosting Compiler Checker

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo`

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Native `--target native`) check sample** | **4.37** | 4.05 | 9.42 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check sample** | **14.03** | 13.42 | 22.69 | 3.21x |

### 5b — Self-Checking `veloc/src/checker.velo` (0 errors, includes ownership)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Native `--target native`) check checker.velo** | **56.29** | 54.92 | 58.01 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check checker.velo** | **162.47** | 161.45 | 164.68 | 2.89x |

## Benchmark 6 — Self-Hosting Bootstrap: Compiling `veloc/src/main.velo` to `.wasm`

Before timing, the runner builds the chain `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` plus an LLVM Native `veloc`, and **aborts unless `veloc2.wasm == veloc3.wasm == LLVM Native veloc output`** (`1,073,922 B`, bit-for-bit). Stage 0's `veloc1.wasm` is `1,144,677 B`.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) -> veloc1.wasm | 344.97 | 329.91 | 389.46 | 1.00x |
| **veloc v0.8.0-dev (LLVM Native `--target native`) -> .wasm** | **440.79** | 428.49 | 509.53 | 1.28x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) -> veloc3.wasm** | **1065.53** | 1049.64 | 1135.03 | 3.09x |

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
