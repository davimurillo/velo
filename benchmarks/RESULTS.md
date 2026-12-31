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
- **Wasmtime Startup Baseline:** `5.46 ms` median (`wasmtime run hello.wasm`).
- **Note on Exact Decimals:** Every VELO financial calculation uses native 128-bit base-10 exact `Decimal` (`38` significant digits, zero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`). The C and Rust references use **manual fixed scale** (`__int128`/`i128` with the scale known at compile time), with no scale-overflow checks and no dynamic scale alignment.
- **Note on Blood & Rattle:** `benchmarks/run_benchmarks.py` includes auto-detected reference harnesses for [**Blood**](https://github.com/anomalyco/blood) and [**Rattle**](https://github.com/anthropics/rattle). They are not installed on this host and **no synthetic numbers are fabricated** (`N/A`).

### What changed since `v0.7.0` (`VELO-SPEC-039`)

- **Inline native `Decimal` engine:** the LLVM backend emits inline fast paths for `+`, `-`, `*` and comparisons (operands that fit in 64 bits) plus **scale-specialized variants** when the compiler infers each operand's scale; every other case calls the same exact engine as before, so results do not change. Benchmark 2 (native) moves from `8.34 ms` to `4.53 ms` (C `3.62 ms`, Rust `3.72 ms`); Benchmark 3 from `6.50 ms` to `4.97 ms`; Benchmark 2b (5M operations) from `187 ms` (measured with `v0.7.0` on this host) to `15.46 ms` (`12x`).
- **`~3.3x` smaller native binaries:** linking uses `-dead_strip` (macOS) / `--gc-sections` (Linux): `1,569,448 B` → `469,080 B` for the integer loop.
- **New C and Rust references** in Benchmarks 2 and 3, plus **scaled Benchmarks 2b/3b** so start-up no longer hides the per-operation cost.
- **Cost of M35 (`VELO-SPEC-038`):** `veloc check` now also lowers to IR and runs the ownership checker, so Benchmark 5b rises from `24.81 ms` to `45.42 ms`; the native bootstrap (Benchmark 6) rises from `360.17 ms` to `390.73 ms` because of the checker and its side tables. Reported as measured.
- **History:** from `v0.6` to `v0.7.0`, native Benchmark 2 went from `22.72 ms` to `8.34 ms` and Benchmark 3 from `14.90 ms` to `6.50 ms`; `veloc` grew from Stages 1–2 Part 1 (`460,684 B`) to the full language (`1,030,502 B` in `v0.7.0`).

## Binary Sizes & Compile Times

| Program | WASM Size | WASM Compile Time | LLVM Native Size | LLVM Native Compile Time |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` | `147.93 ms` | `469,080 B` | `75.06 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` | `6.26 ms` | `491,496 B` | `77.16 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` | `6.20 ms` | `492,096 B` | `72.87 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` | `29.17 ms` | `547,640 B` | `433.79 ms` |
| `veloc/src/main.velo` (complete `veloc`, 17 modules) | `1,061,476 B` | `319.2 ms` | `1,257,088 B` | `3408.9 ms` |

## Benchmark 1 — `Int64` Loop (20,000,000 iterations, expected: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 79.18 | 78.49 | 80.81 | 1.00x |
| C (`Apple clang -O3`) | 79.36 | 78.72 | 81.64 | 1.00x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **80.84** | 78.42 | 82.73 | 1.02x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **98.91** | 97.73 | 100.65 | 1.25x |
| Bun 1.4.4 (JSC JIT) | 654.71 | 651.59 | 672.19 | 8.27x |
| Python 3.12 (CPython) | 1574.42 | 1566.84 | 1605.26 | 19.88x |
| Node.js v24 (V8 JIT) | 2905.84 | 2894.92 | 2961.70 | 36.70x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *Not installed on host (macOS arm64 supported via optional install)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Unsupported on macOS `arm64` (requires Linux `x86-64` AVX2)* |

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, expected: `14755605.0000`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` manual fixed scale) | 3.62 | 2.90 | 14.71 | 1.00x |
| Rust (`rustc -O`, `i128` manual fixed scale) | 3.72 | 3.44 | 14.32 | 1.03x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **4.53** | 3.61 | 12.89 | 1.25x |
| **VELO v0.8.0-dev (WASM/WASI, 128-bit Decimal)** | **8.85** | 7.16 | 10.52 | 2.45x |
| Bun 1.4.4 (BigInt manual fixed scale) | 9.89 | 9.34 | 11.06 | 2.73x |
| Python 3.12 (decimal.Decimal C libmpdec) | 26.18 | 25.98 | 26.71 | 7.24x |
| Node.js v24 (BigInt manual fixed scale) | 115.23 | 112.27 | 157.26 | 31.84x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), manual `i128` fixed scale `bench.blood`) | N/A | N/A | N/A | *Not installed on host; no built-in base-10 `Decimal` literals* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), manual `i128` fixed scale `bench.rt`) | N/A | N/A | N/A | *Requires Linux `x86-64` AVX2; decimal proofs in `AnTT mathlib`, no native financial literals* |

## Benchmark 2b — Scaled Decimal Ledger (5,000,000 tx)

Same program with `n = 5,000,000`. With the fixed scale known at compile time, `clang -O3` almost entirely folds the C loop (its time is essentially process start-up); VELO keeps a dynamic scale and verified exactness on every operation.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` manual fixed scale) | 3.76 | 2.74 | 12.25 | 1.00x |
| Rust (`rustc -O`, `i128` manual fixed scale) | 8.07 | 7.77 | 19.43 | 2.14x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **15.46** | 15.20 | 25.28 | 4.11x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **195.96** | 193.68 | 207.44 | 52.10x |

## Benchmark 3 — Exact `/ 3` Division with `HALF_EVEN` Banker's Rounding (20,000 ops, expected: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` manual HALF_EVEN) | 3.25 | 3.01 | 4.62 | 1.00x |
| Rust (`rustc -O`, `i128` manual HALF_EVEN) | 3.85 | 3.37 | 14.04 | 1.18x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **4.97** | 3.96 | 11.29 | 1.53x |
| **VELO v0.8.0-dev (WASM/WASI, div_round HALF_EVEN)** | **8.20** | 6.72 | 8.74 | 2.53x |
| Bun 1.4.4 (BigInt manual HALF_EVEN) | 8.79 | 8.57 | 9.53 | 2.71x |
| Python 3.12 (decimal.Decimal ROUND_HALF_EVEN) | 25.37 | 24.90 | 25.94 | 7.81x |
| Node.js v24 (BigInt manual HALF_EVEN) | 82.38 | 79.77 | 84.51 | 25.38x |
| Blood / Rattle (C/Rust-like primitives only) | N/A | N/A | N/A | *No built-in `RoundingMode::HALF_EVEN` financial decimal engine* |

## Benchmark 3b — Scaled `HALF_EVEN` Rounding (2,000,000 installments)

`div_round` is still a runtime call per installment (no inline fast path yet); it is the next planned optimization.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` manual HALF_EVEN) | 8.24 | 7.32 | 11.32 | 1.00x |
| Rust (`rustc -O`, `i128` manual HALF_EVEN) | 10.75 | 9.66 | 15.39 | 1.30x |
| **VELO v0.8.0-dev (LLVM Native `--target native`)** | **32.67** | 32.02 | 38.36 | 3.96x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **81.40** | 80.91 | 81.69 | 9.87x |

## Benchmark 4 — Pure-VELO Post-Quantum Suite (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Expected deterministic SHA3-256 checksum: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`. 100% pure VELO with zero C FFI dependencies. No C/Rust reference yet.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev Pure (LLVM Native `--target native`)** | **10.24** | 8.63 | 15.53 | 1.00x |
| **VELO v0.8.0-dev Pure (WASM/WASI + Wasmtime)** | **27.61** | 26.78 | 28.62 | 2.70x |

## Benchmark 5 — `veloc` Self-Hosting Compiler Checker

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo`

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Native `--target native`) check sample** | **5.37** | 5.14 | 9.45 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check sample** | **14.43** | 13.78 | 17.52 | 2.69x |

### 5b — Self-Checking `veloc/src/checker.velo` (0 errors, includes ownership)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Native `--target native`) check checker.velo** | **45.42** | 44.96 | 46.05 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check checker.velo** | **130.81** | 129.88 | 134.65 | 2.88x |

## Benchmark 6 — Self-Hosting Bootstrap: Compiling `veloc/src/main.velo` to `.wasm`

Before timing, the runner builds the chain `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` plus an LLVM Native `veloc`, and **aborts unless `veloc2.wasm == veloc3.wasm == LLVM Native veloc output`** (`993,145 B`, bit-for-bit). Stage 0's `veloc1.wasm` is `1,061,476 B`.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) -> veloc1.wasm | 320.15 | 313.31 | 330.07 | 1.00x |
| **veloc v0.8.0-dev (LLVM Native `--target native`) -> .wasm** | **390.73** | 388.69 | 396.47 | 1.22x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) -> veloc3.wasm** | **963.24** | 960.87 | 983.43 | 3.01x |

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
