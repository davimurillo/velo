<p align="center">
  <img src="../docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="200" />
</p>

# VELO — Benchmarks Reproducibles (`v0.5.0` — WASM/WASI + LLVM Nativo + PQC en VELO Puro)

> 🌐 **Idioma / Language:** [English (`RESULTS.md`)](RESULTS.md) | **Español**
>
> **Principio (§2):** Toda cifra aquí reportada proviene de ejecuciones reproducibles con verificación exacta de salida (`python3 benchmarks/run_benchmarks.py`).

## Entorno de Medición

- **Hardware / SO:** Apple Silicon `arm64` — `macOS 27.3`
- **VELO:** **`v0.5.0`** (`--release`, `VELO_ABI_V0_4`), medido en sus **dos backends oficiales**:
  - `wasm32-wasi` (sandbox *Default Deny* ejecutado con `wasmtime 52.0.1`)
  - `native` (VELO IR → LLVM IR → `clang -O2` + `libvelo_rt_ffi.a` sobre `#![no_std]` `velo-rt-decimal`)
- **Referencias:** C (Apple `clang 21.0.0 -O3`), Rust (`rustc 1.101.0 -O`), Bun (`1.4.4`), Node.js (`v24.14.1`), Python (`3.12.7` + `decimal.Decimal` C `libmpdec`).
- **Metodología:** 1 ejecución de calentamiento + 5 ejecuciones cronometradas (incluyendo arranque de proceso; mediana de arranque de Wasmtime `6.63 ms`), verificando salida exacta idéntica en todos los lenguajes.

## Compilación y Tamaño de Binarios (`v0.5.0`)

| Programa | WASM (`velo build`) | LLVM Nativo (`velo build --target native`) |
|---|---|---|
| `benchmarks/int_loop/bench.velo` | `10,587 bytes` (~10.6 KB) | `83.20 ms` · Mach-O `arm64` estático (`1.57 MB` con runtime) |
| `benchmarks/decimal_ledger/bench.velo` | `9.43 ms` · `10,617 bytes` | `78.00 ms` · Mach-O `arm64` (`1.57 MB`) |
| `benchmarks/decimal_rounding/bench.velo` | `8.39 ms` · `10,628 bytes` | `83.41 ms` · Mach-O `arm64` (`1.57 MB`) |
| `benchmarks/pqc_suite/bench.velo` *(FIPS 202+203+204 + RFC 8439 completo)* | `32.35 ms` · `161,755 bytes` (~158 KB) | `511.26 ms` · Mach-O `arm64` (`1.66 MB`) |

---

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, salida exacta: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (Apple `clang -O3`) | **82.37** | 81.27 | 83.49 | `1.00×` |
| Rust (`rustc -O`) | **83.00** | 82.45 | 83.38 | `1.01×` |
| **VELO v0.5 (LLVM Nativo `--target native`)** | **84.16** | 81.92 | 85.79 | **`1.02×`** |
| **VELO v0.5 (WASM/WASI + Wasmtime)** | **104.03** | 102.85 | 104.67 | **`1.26×`** |
| Bun 1.4.4 (JSC JIT) | 687.55 | 676.46 | 690.90 | `8.35×` |
| Python 3.12 (CPython) | 1621.14 | 1608.17 | 1655.48 | `19.68×` |
| Node.js v24 (V8 JIT) | 3036.74 | 2998.26 | 3151.33 | `36.87×` |

---

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, salida exacta: `14755605.0000`)

*Cero `Float64`. C, Bun y Node usan escala fija manual (`10^4`) sin detección automática de overflow; Python y VELO ejecutan aritmética decimal general exacta (38 dígitos en VELO).*

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | **5.61** | 4.24 | 8.21 | `1.00×` |
| **VELO v0.5 (WASM/WASI, `Decimal` nativo 128b)** | **9.33** | 7.78 | 10.10 | **`1.66×`** |
| **VELO v0.5 (LLVM Nativo `--target native`)** | **12.07** | 9.43 | 15.91 | **`2.15×`** |
| Bun 1.4.4 (`BigInt` escala fija manual) | 12.86 | 12.05 | 32.83 | `2.29×` |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 30.15 | 29.65 | 31.33 | `5.38×` |
| Node.js v24 (`BigInt` escala fija manual) | 92.07 | 91.53 | 148.71 | `16.43×` |

---

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, salida exacta: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| **VELO v0.5 (LLVM Nativo `--target native`)** | **8.21** | 6.45 | 9.72 | **`1.00×`** |
| **VELO v0.5 (WASM/WASI, `div_round HALF_EVEN`)** | **8.97** | 8.43 | 15.61 | **`1.09×`** |
| Bun 1.4.4 (`BigInt` `HALF_EVEN` manual) | 10.84 | 10.39 | 11.25 | `1.32×` |
| Python 3.12 (`decimal.Decimal` `ROUND_HALF_EVEN`) | 29.69 | 28.09 | 34.43 | `3.62×` |
| Node.js v24 (`BigInt` `HALF_EVEN` manual) | 94.86 | 91.79 | 97.20 | `11.55×` |

---

## Benchmark 4 — Suite Poscuántica en VELO Puro (`ML-KEM-768` + `ChaCha20-Poly1305` 1 KB + `ML-DSA-65`)

*Ejecución completa extremo a extremo de NIST FIPS 203 `ML-KEM-768` (KeyGen + sobre `VPQ\x01` Seal + Open con 1 KB RFC 8439 `ChaCha20-Poly1305`) + NIST FIPS 204 `ML-DSA-65` (KeyGen + Sign + Verify) + huella `SHA3-256` (`09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`), escrito 100% en VELO puro portable sin ensamblador ni dependencias C.*

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo |
|---|---:|---:|---:|---:|
| **VELO v0.5 Puro (LLVM Nativo `--target native`)** | **14.15** | 10.69 | 17.86 | **`1.00×`** |
| **VELO v0.5 Puro (WASM/WASI + Wasmtime)** | **29.48** | 28.99 | 30.57 | **`2.08×`** |

---

## Evolución Acumulada (`v0.1` → `v0.4.0` → `v0.5.0`)

| Benchmark | VELO WASM Inicial (`v0.1`) | VELO `v0.5.0` WASM | VELO `v0.5.0` LLVM Nativo |
|---|---:|---:|---:|
| Bucle `i64` (20M) | `93.88 ms` | `104.03 ms` (`1.26×`) | **`84.16 ms`** (`1.02×`, a la par de C y Rust) |
| Contabilidad decimal (50k tx) | `237.44 ms` | **`9.33 ms`** (`1.66×` frente a C manual) | **`12.07 ms`** (`2.15×`, 2.5× más rápido que Python `libmpdec`) |
| División `/ 3` `HALF_EVEN` (20k) | `103.39 ms` | **`8.97 ms`** (`1.09×`, #2) | **`8.21 ms`** (`1.00×`, #1 absoluto) |
| Suite PQC completa (KEM + AEAD + DSA) | *N/A* | **`29.48 ms`** (~158 KB `.wasm`) | **`14.15 ms`** (100% VELO puro, 0 deps C) |
