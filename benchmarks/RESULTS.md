# VELO `v0.7.0` Reproducible Benchmarks (`M34`)

*Idioma: English | [Español](./RESULTS.es.md)*

All numbers below are reproducible on this workspace via:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon), `wasmtime 52.0.1`.
- **Methodology:** 1 warmup run + 5 timed end-to-end process runs per row (minimum, median, and maximum wall-clock milliseconds). Every row verifies its exact expected output before it is timed.
- **Wasmtime Startup Baseline:** `6.10 ms` median (`wasmtime run hello.wasm`, same method as previous releases). The `v0.6.0` report published `264.08 ms`; the cause of that difference (host state vs. toolchain) has not been investigated.
- **Note on Exact Decimals:** Every VELO financial ledger and rounding calculation uses native 128-bit base-10 exact `Decimal` (`38` significant digits, zero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`, explicit currency domain separation).
- **Note on Blood & Rattle:** `benchmarks/run_benchmarks.py` includes auto-detected reference harnesses for [**Blood**](https://github.com/anomalyco/blood) (`benchmarks/*/bench.blood`) and [**Rattle**](https://github.com/anthropics/rattle) (`benchmarks/*/bench.rt`). On this `arm64 / macOS` machine, external compilers were not installed locally so **no estimated or synthetic numbers are fabricated** — both appear below with their verified execution/platform status (`N/A` on host) and architectural comparison.

### What changed since `v0.6.0`

- **New Benchmark 6:** self-hosting bootstrap of the complete `veloc` compiler, gated on the bit-for-bit fixed point `veloc2.wasm == veloc3.wasm == LLVM Native veloc output`.
- **LLVM Native exact decimals:** Benchmark 2 moved from `22.72 ms` (`6.64x` vs C) in `v0.6` to `8.34 ms` (`2.09x`), and Benchmark 3 from `14.90 ms` to `6.50 ms`. LLVM Native binaries also shrank from `~1.93 MB` to `~1.57 MB`. Numbers are reported as measured; this run does not isolate which change caused the improvement.
- **`veloc` grew from Stages 1–2 Part 1 to the full language** (16 modules), so its `.wasm` grew from `460,684 B` to `1,030,502 B` and its checker runs (Benchmark 5) are not directly comparable with `v0.6`.

## Binary Sizes & Compile Times (`velo 0.7.0 --release`)

| Program | WASM Size | WASM Compile Time | LLVM Native Size | LLVM Native Compile Time |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` (`~10.4 KB`) | `147.63 ms` | `1,569,448 B` | `79.78 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` (`~10.4 KB`) | `6.30 ms` | `1,569,464 B` | `73.31 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` (`~10.4 KB`) | `6.00 ms` | `1,569,488 B` | `68.47 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` (`~158.3 KB`) | `30.26 ms` | `1,661,720 B` | `437.85 ms` |
| `veloc/src/main.velo` (complete `veloc`, 16 modules) | `1,030,502 B` (`~1.0 MB`) | `313.2 ms` | `2,339,040 B` | `3374.7 ms` |

## Benchmark 1 — `Int64` Loop (20,000,000 iterations, expected: `33648008`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 81.91 | 80.86 | 83.42 | 1.00x |
| C (`Apple clang -O3`) | 82.24 | 80.66 | 82.75 | 1.00x |
| **VELO v0.7 (LLVM Native `--target native`)** | **83.93** | 82.04 | 84.59 | 1.02x |
| **VELO v0.7 (WASM/WASI + Wasmtime)** | **103.19** | 100.40 | 105.61 | 1.26x |
| Bun 1.4.4 (JSC JIT) | 669.29 | 665.05 | 673.24 | 8.17x |
| Python 3.12 (CPython) | 1598.03 | 1578.48 | 1603.68 | 19.51x |
| Node.js v24 (V8 JIT) | 2976.95 | 2951.22 | 3233.34 | 36.35x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *Not installed on host (macOS arm64 supported via optional install)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Unsupported on macOS `arm64` (requires Linux `x86-64` AVX2)* |

## Benchmark 2 — Exact Financial Decimal Ledger (50,000 tx, expected: `14755605.0000`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| C (`-O3`, manual fixed-scale `__int128`) | 3.99 | 3.47 | 4.89 | 1.00x |
| **VELO v0.7 (LLVM Native `--target native`)** | **8.34** | 7.49 | 16.52 | 2.09x |
| Bun 1.4.4 (manual `BigInt` fixed scale) | 10.62 | 9.86 | 11.05 | 2.66x |
| **VELO v0.7 (WASM/WASI, 128-bit Decimal)** | **10.66** | 9.99 | 11.61 | 2.67x |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 26.88 | 26.67 | 27.40 | 6.74x |
| Node.js v24 (manual `BigInt` fixed scale) | 118.17 | 115.31 | 120.44 | 29.62x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), manual `i128` fixed scale `bench.blood`) | N/A | N/A | N/A | *Not installed on host; no built-in base-10 `Decimal` literals* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), manual `i128` fixed scale `bench.rt`) | N/A | N/A | N/A | *Requires Linux `x86-64` AVX2; decimal proofs in `AnTT mathlib`, no native financial literals* |

## Benchmark 3 — Exact `/ 3` Division with `HALF_EVEN` Banker's Rounding (20,000 ops, expected: `4733100.00`)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.7 (LLVM Native `--target native`)** | **6.50** | 5.11 | 13.27 | **1.00x** |
| **VELO v0.7 (WASM/WASI, `div_round HALF_EVEN`)** | **8.30** | 8.09 | 8.76 | 1.28x |
| Bun 1.4.4 (manual `BigInt HALF_EVEN`) | 9.30 | 8.77 | 11.48 | 1.43x |
| Python 3.12 (`decimal.Decimal ROUND_HALF_EVEN`) | 25.96 | 25.27 | 26.16 | 3.99x |
| Node.js v24 (manual `BigInt HALF_EVEN`) | 85.81 | 84.51 | 127.64 | 13.19x |
| Blood / Rattle (C/Rust-like primitives only) | N/A | N/A | N/A | *No built-in `RoundingMode::HALF_EVEN` financial decimal engine* |

## Benchmark 4 — Pure-VELO Post-Quantum Suite (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Expected deterministic SHA3-256 checksum: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`.
100% pure VELO (`std::sha3`, `std::crypto::pqc`, `std::crypto::pqc_dsa`, `std::crypto::aead`) with zero C FFI dependencies.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **VELO v0.7 Pure (LLVM Native `--target native`)** | **13.17** | 11.15 | 14.14 | **1.00x** |
| **VELO v0.7 Pure (WASM/WASI + Wasmtime)** | **27.39** | 27.12 | 28.30 | 2.08x |

## Benchmark 5 — `veloc` Self-Hosting Compiler Checker (`veloc v0.7` in pure VELO)

Full end-to-end lexing, parsing, AST construction, type inference, exact decimal validation, mutability verification, and Default-Deny effect analysis executed by compiled `veloc` binaries (`veloc/src/main.velo`). Both backends emit bit-for-bit identical RFC 8259 JSON.

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo` (210 exprs, 20 exact decimals)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.7 (LLVM Native `--target native`)** | **9.71** | 6.03 | 10.29 | **1.00x** |
| **veloc v0.7 (WASM/WASI + Wasmtime)** | **15.68** | 12.05 | 17.64 | 1.61x |

### 5b — Self-Checking `veloc/src/checker.velo` (0 errors)

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| **veloc v0.7 (LLVM Native `--target native`)** | **24.81** | 24.66 | 24.96 | **1.00x** |
| **veloc v0.7 (WASM/WASI + Wasmtime)** | **67.18** | 66.67 | 67.60 | 2.71x |

## Benchmark 6 — Self-Hosting Bootstrap: Compiling `veloc/src/main.velo` to `.wasm`

Before timing, the runner builds the chain `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` plus an LLVM Native `veloc`, and **aborts unless `veloc2.wasm == veloc3.wasm == LLVM Native veloc output`** (`965,730 B`, bit-for-bit). Stage 0's `veloc1.wasm` is `1,030,502 B`: `veloc` emits a `~6%` smaller module of itself.

| Implementation | Median (ms) | Min (ms) | Max (ms) | Relative to Fastest |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) → `veloc1.wasm` | 303.79 | 298.75 | 309.68 | 1.00x |
| **veloc v0.7 (LLVM Native `--target native`)** → `.wasm` | **360.17** | 354.35 | 363.07 | 1.19x |
| **veloc v0.7 (WASM/WASI + Wasmtime)** → `veloc3.wasm` | **871.27** | 865.14 | 876.07 | 2.87x |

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
