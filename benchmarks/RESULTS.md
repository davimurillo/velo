# VELO `v0.8.0-dev` Reproducible Benchmarks (`feature/VELO-08` branch; baseline `v0.7.0`)

*Idioma: English | [Español](./RESULTS.es.md)*

All numbers below are reproducible on this workspace via:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon), `wasmtime 52.0.1`.
- **Methodology:** 1 warmup run + **11** timed end-to-end process runs per row (minimum, median and maximum wall-clock milliseconds; `v0.7.0` used 5). Every row verifies its exact expected output before it is timed. Few-millisecond rows are dominated by process start-up (~3 ms for a minimal native binary) and have noisy maxima: the median is the reference figure.
- **Wasmtime Startup Baseline:** `5.68 ms` median (`wasmtime run hello.wasm`).
- **Note on Exact Decimals:** Every VELO financial calculation uses native 128-bit base-10 exact `Decimal` (`38` significant digits, zero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`). The C and Rust references use **manual fixed scale** (`__int128`/`i128` with the scale known at compile time), with no scale-overflow checks and no dynamic scale alignment.
- **Note on Blood & Rattle:** `benchmarks/run_benchmarks.py` includes auto-detected reference harnesses for [**Blood**](https://github.com/anomalyco/blood) and [**Rattle**](https://github.com/anthropics/rattle). They are not installed on this host and **no synthetic numbers are fabricated** (`N/A`).

### What changed since `v0.7.0` (`VELO-SPEC-039`)

- **Inline native `Decimal` engine:** the LLVM backend emits inline fast paths for `+`, `-`, `*`, comparisons and `div_round` (operands that fit in 64 bits) plus **scale-specialized variants** when the compiler infers each operand's scale (for `div_round` with a constant target scale the shift is constant and LLVM turns division by a constant into multiplications); every other case calls the same exact engine as before, so results do not change. Benchmark 2 (native) moves from `8.34 ms` to `3.74 ms` (C `4.39 ms`, Rust `4.23 ms`); Benchmark 3 from `6.50 ms` to `4.04 ms`; Benchmark 2b (5M operations) from `187 ms` and Benchmark 3b (2M installments) from `62.8 ms` (both measured with the `v0.7.0` compiler on this host) to `15.76 ms` and `9.68 ms` (C `3.38`/`8.48 ms`, Rust `7.92`/`11.13 ms`). **The 50k/20k rows are within process start-up noise** (maxima up to ~15 ms for every implementation); the reliable comparison with C and Rust is Benchmarks 2b/3b.
- **`~47x` smaller native binaries and C-level start-up:** linking uses `-dead_strip` (macOS) / `--gc-sections` (Linux), and the native runtime no longer pulls in the Rust standard library's panic/backtrace machinery (direct `write(2)` output, `panic = "abort"`, no panicking indexing in the `Decimal` engine and, on macOS, 128-bit division from libSystem): `1,569,448 B` → `33,656 B` for the integer loop; a `hello world` starts as fast as its C equivalent (previously `~0.25 ms` slower).
- **New C and Rust references** in Benchmarks 2 and 3, plus **scaled Benchmarks 2b/3b** so start-up no longer hides the per-operation cost.
- **C reference for the post-quantum suite (Benchmark 4):** OpenSSL prints the same checksum as VELO; native VELO `9.24 ms` vs C/OpenSSL `7.48 ms`.
- **Cost of M35 (`VELO-SPEC-038`):** `veloc check` now also lowers to IR and runs the ownership checker, so Benchmark 5b rises from `24.81 ms` to `56.81 ms`; the native bootstrap (Benchmark 6) rises from `360.17 ms` to `441.22 ms` because of the checker and its side tables. Reported as measured.
- **History:** from `v0.6` to `v0.7.0`, native Benchmark 2 went from `22.72 ms` to `8.34 ms` and Benchmark 3 from `14.90 ms` to `6.50 ms`; `veloc` grew from Stages 1–2 Part 1 (`460,684 B`) to the full language (`1,030,502 B` in `v0.7.0`).

## Binary Sizes & Compile Times

| Program | WASM Size | WASM Compile Time | LLVM Native Size | LLVM Native Compile Time |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` | `259.87 ms` | `33,656 B` | `81.37 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` | `15.10 ms` | `34,808 B` | `74.56 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` | `10.72 ms` | `35,024 B` | `77.01 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` | `30.10 ms` | `537,224 B` | `433.19 ms` |
| `veloc/src/main.velo` (complete `veloc`, 17 modules) | `1,144,677 B` | `343.7 ms` | `1,284,992 B` | `3739.1 ms` |

## Benchmark 1 — `Int64` Loop (20,000,000 iterations, expected: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`Apple clang -O3`) | 80.11 | 78.81 | 81.58 | 1.00x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **80.48** | 79.44 | 81.81 | 1.00x |
| Rust (`rustc -O`) | 80.93 | 80.12 | 84.61 | 1.01x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **103.89** | 101.21 | 107.14 | 1.30x |
| Bun 1.4.4 (JSC JIT) | 685.30 | 678.93 | 719.71 | 8.55x |
| Python 3.12 (CPython) | 1599.32 | 1591.88 | 1626.14 | 19.96x |
| Node.js v24 (V8 JIT) | 2951.19 | 2902.96 | 2960.18 | 36.84x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *Not installed on host (macOS arm64 supported via optional install)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Unsupported on macOS `arm64` (requires Linux `x86-64` AVX2)* |

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, expected: `14755605.0000`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **3.74** | 3.10 | 16.57 | 1.00x |
| Rust (`rustc -O`, `i128` manual fixed scale) | 4.23 | 3.42 | 13.97 | 1.13x |
| C (`-O3`, `__int128` manual fixed scale) | 4.39 | 2.81 | 13.22 | 1.18x |
| **VELO v0.8.0-dev (WASM/WASI, 128-bit Decimal)** | **7.92** | 7.18 | 10.66 | 2.12x |
| Bun 1.4.4 (BigInt manual fixed scale) | 9.70 | 9.38 | 10.27 | 2.60x |
| Python 3.12 (decimal.Decimal C libmpdec) | 26.87 | 25.99 | 27.46 | 7.19x |
| Node.js v24 (BigInt manual fixed scale) | 117.19 | 85.74 | 121.54 | 31.37x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), manual `i128` fixed scale `bench.blood`) | N/A | N/A | N/A | *Not installed on host; no built-in base-10 `Decimal` literals* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), manual `i128` fixed scale `bench.rt`) | N/A | N/A | N/A | *Requires Linux `x86-64` AVX2; decimal proofs in `AnTT mathlib`, no native financial literals* |

## Benchmark 2b — Scaled Decimal Ledger (5,000,000 tx)

Same program with `n = 5,000,000`. With the fixed scale known at compile time, `clang -O3` almost entirely folds the C loop (its time is essentially process start-up); VELO keeps a dynamic scale and verified exactness on every operation.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` manual fixed scale) | 3.38 | 2.91 | 5.08 | 1.00x |
| Rust (`rustc -O`, `i128` manual fixed scale) | 7.92 | 7.16 | 17.76 | 2.35x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **15.76** | 15.37 | 21.83 | 4.67x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **197.29** | 195.99 | 236.25 | 58.42x |

## Benchmark 3 — Exact `/ 3` Division with `HALF_EVEN` Banker's Rounding (20,000 ops, expected: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **4.04** | 3.15 | 13.18 | 1.00x |
| C (`-O3`, `__int128` manual HALF_EVEN) | 4.08 | 3.17 | 7.78 | 1.01x |
| Rust (`rustc -O`, `i128` manual HALF_EVEN) | 4.35 | 2.82 | 16.75 | 1.08x |
| **VELO v0.8.0-dev (WASM/WASI, div_round HALF_EVEN)** | **7.72** | 6.18 | 8.78 | 1.91x |
| Bun 1.4.4 (BigInt manual HALF_EVEN) | 9.23 | 8.87 | 10.05 | 2.29x |
| Python 3.12 (decimal.Decimal ROUND_HALF_EVEN) | 25.74 | 25.10 | 27.41 | 6.37x |
| Node.js v24 (BigInt manual HALF_EVEN) | 87.61 | 81.79 | 91.27 | 21.69x |
| Blood / Rattle (C/Rust-like primitives only) | N/A | N/A | N/A | *No built-in `RoundingMode::HALF_EVEN` financial decimal engine* |

## Benchmark 3b — Scaled `HALF_EVEN` Rounding (2,000,000 installments)

`div_round` has an inline fast path (64/128-bit division in registers and all 6 rounding modes); out-of-range cases still go to the exact engine.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` manual HALF_EVEN) | 8.48 | 7.88 | 11.39 | 1.00x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **9.68** | 8.86 | 12.42 | 1.14x |
| Rust (`rustc -O`, `i128` manual HALF_EVEN) | 11.13 | 10.21 | 14.92 | 1.31x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **83.00** | 81.82 | 86.43 | 9.79x |

## Benchmark 4 — Pure-VELO Post-Quantum Suite (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Expected deterministic SHA3-256 checksum: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`. The VELO version is 100% pure VELO with zero C FFI dependencies. The C reference (`benchmarks/pqc_suite/bench_openssl.c`) runs the same deterministic suite on OpenSSL (a production implementation with assembly-optimized routines) and prints **the same checksum**, cross-validating VELO's `VPQ\x01` envelope, ML-KEM-768 ciphertext and ML-DSA-65 signature against OpenSSL. Both timings include process start-up (~2.3–2.5 ms); OpenSSL's also includes loading its providers.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, OpenSSL 3.6.2 static libcrypto) | 7.48 | 6.80 | 16.69 | 1.00x |
| **VELO v0.8.0-dev Pure (LLVM Native `--target native`)** | **9.24** | 8.72 | 12.01 | 1.24x |
| **VELO v0.8.0-dev Pure (WASM/WASI + Wasmtime)** | **27.32** | 26.94 | 28.23 | 3.65x |

## Benchmark 5 — `veloc` Self-Hosting Compiler Checker

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo`

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Native `--target native`) check sample** | **4.10** | 3.97 | 6.39 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check sample** | **14.08** | 13.76 | 15.64 | 3.43x |

### 5b — Self-Checking `veloc/src/checker.velo` (0 errors, includes ownership)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Native `--target native`) check checker.velo** | **56.81** | 56.03 | 57.65 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check checker.velo** | **164.60** | 161.62 | 165.66 | 2.90x |

## Benchmark 6 — Self-Hosting Bootstrap: Compiling `veloc/src/main.velo` to `.wasm`

Before timing, the runner builds the chain `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` plus an LLVM Native `veloc`, and **aborts unless `veloc2.wasm == veloc3.wasm == LLVM Native veloc output`** (`1,073,922 B`, bit-for-bit). Stage 0's `veloc1.wasm` is `1,144,677 B`.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) -> veloc1.wasm | 341.20 | 335.84 | 348.43 | 1.00x |
| **veloc v0.8.0-dev (LLVM Native `--target native`) -> .wasm** | **441.22** | 436.40 | 458.02 | 1.29x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) -> veloc3.wasm** | **1079.95** | 1061.86 | 1121.06 | 3.17x |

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
