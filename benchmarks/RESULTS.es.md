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
- **Línea base de arranque Wasmtime:** `264.08 ms` mediana en arranque en frío tras compilar (`wasmtime 52.0.1` lanzando `hello.wasm` recién compilado).
- **Nota sobre decimales exactos:** Toda operación financiera de VELO usa aritmética `Decimal` nativa de 128 bits base 10 (`38` dígitos significativos, cero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP` y separación explícita de monedas).
- **Nota sobre Blood y Rattle:** `benchmarks/run_benchmarks.py` ya incluye implementaciones de referencia con autodetección para [**Blood**](https://github.com/anomalyco/blood) (`benchmarks/*/bench.blood`) y [**Rattle**](https://github.com/anthropics/rattle) (`benchmarks/*/bench.rt`). En este equipo `arm64 / macOS` no se instalaron compiladores externos de terceros y **no se fabrican métricas sintéticas**; ambos aparecen en las tablas con su estado real (`N/A`) y su comparativa técnica verificada.

## Tamaños Binarios y Tiempos de Compilación (`velo 0.6.0 --release`)

| Programa | Tamaño WASM | Compilación WASM | Tamaño Nativo LLVM | Compilación Nativo LLVM |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` (`~10.4 KB`) | `440.44 ms` | `1,928,936 B` | `94.31 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` (`~10.4 KB`) | `9.09 ms` | `1,928,952 B` | `74.89 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` (`~10.4 KB`) | `9.19 ms` | `1,928,976 B` | `75.81 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` (`~158.3 KB`) | `36.72 ms` | `2,021,224 B` | `451.00 ms` |
| `veloc/src/main.velo` (`veloc` Etapas 1–2 Parte 1) | `460,684 B` (`~449.9 KB`) | `126.6 ms` | `2,269,376 B` | `1576.4 ms` |

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, esperado: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`Apple clang -O3`) | 81.57 | 80.27 | 84.22 | 1.00x |
| Rust (`rustc -O`) | 81.71 | 80.45 | 83.53 | 1.00x |
| **VELO v0.6 (LLVM Nativo `--target native`)** | **82.58** | 81.97 | 85.04 | 1.01x |
| **VELO v0.6 (WASM/WASI + Wasmtime)** | **98.98** | 98.49 | 100.87 | 1.21x |
| Bun 1.4.4 (JSC JIT) | 664.79 | 658.85 | 941.66 | 8.15x |
| Python 3.12 (CPython) | 1614.47 | 1568.34 | 1636.84 | 19.79x |
| Node.js v24 (V8 JIT) | 2936.34 | 2920.06 | 3183.33 | 36.00x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *No instalado en este equipo (soporta macOS arm64 mediante instalación opcional)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Incompatible con macOS `arm64` (exige Linux `x86-64` con AVX2)* |

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, esperado: `14755605.0000`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | 3.42 | 2.66 | 9.20 | 1.00x |
| **VELO v0.6 (WASM/WASI, `Decimal` nativo 128b)** | **7.92** | 7.08 | 8.25 | 2.32x |
| Bun 1.4.4 (`BigInt` escala fija manual) | 10.61 | 10.24 | 11.31 | 3.10x |
| **VELO v0.6 (LLVM Nativo `--target native`)** | **22.72** | 20.33 | 30.77 | 6.64x |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 28.92 | 28.28 | 29.48 | 8.46x |
| Node.js v24 (`BigInt` escala fija manual) | 120.45 | 116.21 | 169.92 | 35.23x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `i128` escala fija manual `bench.blood`) | N/A | N/A | N/A | *No instalado en host; sin literales `Decimal` base-10 nativos* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `i128` escala fija manual `bench.rt`) | N/A | N/A | N/A | *Requiere Linux `x86-64` AVX2; decimales en `AnTT mathlib`, sin literales financieros nativos* |

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, esperado: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.6 (WASM/WASI, `div_round HALF_EVEN`)** | **6.95** | 6.27 | 7.18 | **1.00x** |
| Bun 1.4.4 (`BigInt HALF_EVEN` manual) | 9.93 | 9.64 | 10.10 | 1.43x |
| **VELO v0.6 (LLVM Nativo `--target native`)** | **14.90** | 11.58 | 20.24 | 2.14x |
| Python 3.12 (`decimal.Decimal ROUND_HALF_EVEN`) | 29.12 | 28.10 | 36.63 | 4.19x |
| Node.js v24 (`BigInt HALF_EVEN` manual) | 89.89 | 89.40 | 91.73 | 12.93x |
| Blood / Rattle (solo primitivas tipo C/Rust) | N/A | N/A | N/A | *Sin motor decimal financiero `RoundingMode::HALF_EVEN` nativo en el lenguaje* |

## Benchmark 4 — Suite Poscuántica en VELO Puro (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Checksum SHA3-256 determinista esperado: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`.
100% VELO puro (`std::sha3`, `std::crypto::pqc`, `std::crypto::pqc_dsa`, `std::crypto::aead`) con cero dependencias FFI en C.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.6 Puro (LLVM Nativo `--target native`)** | **24.95** | 24.25 | 25.82 | **1.00x** |
| **VELO v0.6 Puro (WASM/WASI + Wasmtime)** | **27.02** | 26.86 | 28.15 | 1.08x |

## Benchmark 5 — Compilador Self-Hosting `veloc` Stage 1 (`veloc v0.6` en VELO puro)

Análisis completo de extremo a extremo (lexer, parser, AST, inferencia de tipos, validación decimal exacta, mutabilidad y análisis de efectos Default-Deny) ejecutado por el compilador `veloc` (`veloc/src/main.velo`). Ambos backends emiten JSON RFC 8259 idéntico bit a bit.

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo` (210 exprs, 20 decimales exactos)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.6 (LLVM Nativo `--target native`)** | **7.31** | 7.05 | 8.16 | **1.00x** |
| **veloc v0.6 (WASM/WASI + Wasmtime)** | **9.96** | 9.58 | 10.39 | 1.36x |

### 5b — Auto-verificación sobre sí mismo (`veloc check veloc/src/checker.velo` — 52 funciones, 7,423 exprs, 0 errores)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.6 (WASM/WASI + Wasmtime)** | **41.57** | 41.02 | 41.75 | **1.00x** |
| **veloc v0.6 (LLVM Nativo `--target native`)** | **42.03** | 41.86 | 42.43 | 1.01x |

---

## Matriz Comparativa y Disponibilidad en Host: VELO vs Blood (`anomalyco/blood`) vs Rattle (`anthropics/rattle`)

Por qué Blood y Rattle figuran como `N/A` en esta estación `arm64 / macOS` y cómo se comparan de forma verificable sus arquitecturas:

| Criterio | **VELO** (`v0.6.0` + `veloc` M30) | **Blood** ([`anomalyco/blood`](https://github.com/anomalyco/blood)) | **Rattle** ([`anthropics/rattle`](https://github.com/anthropics/rattle)) |
|---|---|---|---|
| **Madurez y Estabilidad** | ABI versionada (`VELO_ABI_V0_4`), cero crates Rust externos, `166` pruebas en el workspace (`AT-01..AT-37`) | Pre-alfa temprana (`v0.0.x`), sin compatibilidad garantizada antes de `1.0` | Vista previa experimental de investigación (Anthropic) |
| **Soporte Apple Silicon (`macOS arm64`)** | **Verificado nativamente** (LLVM Nativo + Wasmtime) | Soportado (macOS 15+ arm64 / Linux; no preinstalado aquí) | **No soportado** en repositorio oficial — exige **Linux x86-64 + AVX2**, 16–32 GiB RAM, ~10 GB disco, Bazelisk y bootstrap de ~4–6h |
| **`Decimal` Financiero Nativo (`0.1 + 0.2 == 0.3`)** | **Nativo en compilador/IR/runtime** (128 bits base-10, 6 modos de redondeo, `Money<C>`, cero `Float64`) | No (`i128`/`f64` estándar; escala fija manual con `i128` en `bench.blood`) | Sin literales monetarios nativos (enteros estilo Rust; propiedades matemáticas vía `AnTT mathlib`) |
| **Memoria y Seguridad** | Ownership + borrowing CFG/NLL sin GC obligatorio; perfil explícito `VELO SYSTEMS` `unsafe` | Semántica de valor + ownership léxico sin anotaciones explícitas de lifetimes | Seguridad tipo Rust + pruebas formales dependientes (`requires`/`ensures`/`#[total]`) vía `AnTT` |
| **Efectos y Permisos** | Efectos estáticos *Default Deny* (`E0501`) + permisos en ejecución (`--allow-fs`, `--allow-env`, `--allow-random`) | Efectos tipados (`needs {}` / `fails {}`) verificados en compilación | Diseño abierto en documentación para syscalls/hilos; foco en pruebas formales de código máquina |
| **Criptografía Poscuántica Integrada** | **Sí** (`ML-KEM-768`, `ML-DSA-65`, `ChaCha20-Poly1305`, `SHA-3`, verificada con OpenSSL 3.6.2) | Documentación advierte explícitamente no usar TLS/cripto pre-alfa en producción | Investigación en verificación formal; no enfocado en criptografía poscuántica |
| **Cómo medir en tu equipo** | Incluido en este repositorio | Instalar desde `anomalyco/blood` (`~/.blood/bin/blood`) y volver a ejecutar `python3 benchmarks/run_benchmarks.py` | Ejecutar en un equipo Linux x86-64 AVX2 con `rattle` instalado y lanzar `python3 benchmarks/run_benchmarks.py` |
