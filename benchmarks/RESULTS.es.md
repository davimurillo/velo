# Benchmarks Reproducibles de VELO `v0.6.0` (`M29`)

*Idioma: [English](./RESULTS.md) | Español*

Todos los resultados siguientes son reproducibles directamente desde este repositorio mediante:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon)
- **Metodología:** 1 ejecución de calentamiento + 5 ejecuciones cronometradas de extremo a extremo por fila (mínimo, mediana y máximo en milisegundos).
- **Línea base de arranque Wasmtime:** `7.27 ms` mediana (`wasmtime 52.0.1` lanzando un binario WASI mínimo de VELO).
- **Nota sobre decimales exactos:** Toda operación financiera de VELO usa aritmética `Decimal` nativa de 128 bits base 10 (`38` dígitos significativos, cero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP` y separación explícita de monedas).

## Tamaños Binarios y Tiempos de Compilación (`velo 0.6.0 --release`)

| Programa | Tamaño WASM | Compilación WASM | Tamaño Nativo LLVM | Compilación Nativo LLVM |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` (`~10.4 KB`) | `153.51 ms` | `1,928,936 B` | `93.89 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` (`~10.4 KB`) | `9.66 ms` | `1,928,952 B` | `85.86 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` (`~10.4 KB`) | `7.54 ms` | `1,928,976 B` | `79.79 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` (`~158.3 KB`) | `29.39 ms` | `2,021,224 B` | `475.09 ms` |
| `veloc/src/main.velo` (`veloc` Stage 1) | `260,724 B` (`~254.6 KB`) | `93.7 ms` | `2,091,024 B` | `892.0 ms` |

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, esperado: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.6 (LLVM Nativo `--target native`)** | **82.11** | 81.78 | 83.03 | **1.00x** |
| C (`Apple clang -O3`) | 82.46 | 81.48 | 83.68 | 1.00x |
| Rust (`rustc -O`) | 82.82 | 81.99 | 101.92 | 1.01x |
| **VELO v0.6 (WASM/WASI + Wasmtime)** | **102.77** | 102.39 | 103.41 | 1.25x |
| Bun 1.4.4 (JSC JIT) | 691.33 | 687.12 | 948.50 | 8.42x |
| Python 3.12 (CPython) | 1640.62 | 1596.68 | 1714.10 | 19.98x |
| Node.js v24 (V8 JIT) | 3024.80 | 2976.80 | 3233.90 | 36.84x |

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, esperado: `14755605.0000`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | 3.97 | 3.64 | 5.37 | 1.00x |
| **VELO v0.6 (WASM/WASI, `Decimal` nativo 128b)** | **9.28** | 8.88 | 9.95 | 2.34x |
| Bun 1.4.4 (`BigInt` escala fija manual) | 12.69 | 12.21 | 13.90 | 3.19x |
| **VELO v0.6 (LLVM Nativo `--target native`)** | **24.16** | 21.42 | 31.44 | 6.08x |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 30.73 | 30.51 | 31.69 | 7.74x |
| Node.js v24 (`BigInt` escala fija manual) | 110.06 | 88.15 | 133.62 | 27.71x |

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, esperado: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.6 (WASM/WASI, `div_round HALF_EVEN`)** | **7.68** | 7.31 | 11.38 | **1.00x** |
| Bun 1.4.4 (`BigInt HALF_EVEN` manual) | 11.84 | 11.40 | 12.14 | 1.54x |
| **VELO v0.6 (LLVM Nativo `--target native`)** | **13.74** | 12.28 | 17.48 | 1.79x |
| Python 3.12 (`decimal.Decimal ROUND_HALF_EVEN`) | 30.91 | 29.04 | 31.53 | 4.03x |
| Node.js v24 (`BigInt HALF_EVEN` manual) | 95.28 | 94.08 | 98.47 | 12.41x |

## Benchmark 4 — Suite Poscuántica en VELO Puro (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Checksum SHA3-256 determinista esperado: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`.
100% VELO puro (`std::sha3`, `std::crypto::pqc`, `std::crypto::pqc_dsa`, `std::crypto::aead`) con cero dependencias FFI en C.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.6 Puro (LLVM Nativo `--target native`)** | **26.28** | 25.15 | 42.45 | **1.00x** |
| **VELO v0.6 Puro (WASM/WASI + Wasmtime)** | **29.24** | 28.73 | 29.87 | 1.11x |

## Benchmark 5 — Compilador Self-Hosting `veloc` Stage 1 (`veloc v0.6` en VELO puro)

Análisis completo de extremo a extremo (lexer, parser, AST, inferencia de tipos, validación decimal exacta, mutabilidad y análisis de efectos Default-Deny) ejecutado por el compilador `veloc` (`veloc/src/main.velo`). Ambos backends emiten JSON RFC 8259 idéntico bit a bit.

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo` (210 exprs, 20 decimales exactos)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.6 (LLVM Nativo `--target native`)** | **8.80** | 7.19 | 9.94 | **1.00x** |
| **veloc v0.6 (WASM/WASI + Wasmtime)** | **10.03** | 9.50 | 11.12 | 1.14x |

### 5b — Auto-verificación sobre sí mismo (`veloc check veloc/src/checker.velo` — 52 funciones, 7,295 exprs, 0 errores)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.6 (WASM/WASI + Wasmtime)** | **42.99** | 42.41 | 43.36 | **1.00x** |
| **veloc v0.6 (LLVM Nativo `--target native`)** | **43.38** | 43.15 | 44.05 | 1.01x |
