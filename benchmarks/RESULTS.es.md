# Benchmarks Reproducibles de VELO `v0.7.0` (`M34`)

*Idioma: [English](./RESULTS.md) | Español*

Todos los resultados siguientes son reproducibles directamente desde este repositorio mediante:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon), `wasmtime 52.0.1`.
- **Metodología:** 1 ejecución de calentamiento + 5 ejecuciones cronometradas de extremo a extremo por fila (mínimo, mediana y máximo en milisegundos). Cada fila verifica su salida exacta esperada antes de cronometrarse.
- **Línea base de arranque Wasmtime:** `6.10 ms` de mediana (`wasmtime run hello.wasm`, mismo método que en versiones anteriores). El informe `v0.6.0` publicó `264.08 ms`; no se ha investigado la causa de esa diferencia (estado del equipo frente a cambios de herramientas).
- **Nota sobre decimales exactos:** Toda operación financiera de VELO usa aritmética `Decimal` nativa de 128 bits base 10 (`38` dígitos significativos, cero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP` y separación explícita de monedas).
- **Nota sobre Blood y Rattle:** `benchmarks/run_benchmarks.py` ya incluye implementaciones de referencia con autodetección para [**Blood**](https://github.com/anomalyco/blood) (`benchmarks/*/bench.blood`) y [**Rattle**](https://github.com/anthropics/rattle) (`benchmarks/*/bench.rt`). En este equipo `arm64 / macOS` no se instalaron compiladores externos de terceros y **no se fabrican métricas sintéticas**; ambos aparecen en las tablas con su estado real (`N/A`) y su comparativa técnica verificada.

### Qué cambió desde `v0.6.0`

- **Nuevo Benchmark 6:** bootstrap *self-hosting* del compilador `veloc` completo, condicionado al punto fijo bit-a-bit `veloc2.wasm == veloc3.wasm == salida de veloc LLVM Nativo`.
- **Decimales exactos en LLVM Nativo:** el Benchmark 2 pasó de `22.72 ms` (`6.64x` frente a C) en `v0.6` a `8.34 ms` (`2.09x`), y el Benchmark 3 de `14.90 ms` a `6.50 ms`. Los binarios nativos también bajaron de `~1.93 MB` a `~1.57 MB`. Las cifras se reportan tal como se midieron; esta ejecución no aísla qué cambio produjo la mejora.
- **`veloc` creció de las Etapas 1–2 Parte 1 al lenguaje completo** (16 módulos): su `.wasm` pasó de `460,684 B` a `1,030,502 B` y sus tiempos de verificación (Benchmark 5) no son directamente comparables con `v0.6`.

## Tamaños Binarios y Tiempos de Compilación (`velo 0.7.0 --release`)

| Programa | Tamaño WASM | Compilación WASM | Tamaño Nativo LLVM | Compilación Nativo LLVM |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` (`~10.4 KB`) | `147.63 ms` | `1,569,448 B` | `79.78 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` (`~10.4 KB`) | `6.30 ms` | `1,569,464 B` | `73.31 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` (`~10.4 KB`) | `6.00 ms` | `1,569,488 B` | `68.47 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` (`~158.3 KB`) | `30.26 ms` | `1,661,720 B` | `437.85 ms` |
| `veloc/src/main.velo` (`veloc` completo, 16 módulos) | `1,030,502 B` (`~1.0 MB`) | `313.2 ms` | `2,339,040 B` | `3374.7 ms` |

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, esperado: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 81.91 | 80.86 | 83.42 | 1.00x |
| C (`Apple clang -O3`) | 82.24 | 80.66 | 82.75 | 1.00x |
| **VELO v0.7 (LLVM Nativo `--target native`)** | **83.93** | 82.04 | 84.59 | 1.02x |
| **VELO v0.7 (WASM/WASI + Wasmtime)** | **103.19** | 100.40 | 105.61 | 1.26x |
| Bun 1.4.4 (JSC JIT) | 669.29 | 665.05 | 673.24 | 8.17x |
| Python 3.12 (CPython) | 1598.03 | 1578.48 | 1603.68 | 19.51x |
| Node.js v24 (V8 JIT) | 2976.95 | 2951.22 | 3233.34 | 36.35x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *No instalado en este equipo (soporta macOS arm64 mediante instalación opcional)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Incompatible con macOS `arm64` (exige Linux `x86-64` con AVX2)* |

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, esperado: `14755605.0000`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | 3.99 | 3.47 | 4.89 | 1.00x |
| **VELO v0.7 (LLVM Nativo `--target native`)** | **8.34** | 7.49 | 16.52 | 2.09x |
| Bun 1.4.4 (`BigInt` escala fija manual) | 10.62 | 9.86 | 11.05 | 2.66x |
| **VELO v0.7 (WASM/WASI, `Decimal` nativo 128b)** | **10.66** | 9.99 | 11.61 | 2.67x |
| Python 3.12 (`decimal.Decimal` C `libmpdec`) | 26.88 | 26.67 | 27.40 | 6.74x |
| Node.js v24 (`BigInt` escala fija manual) | 118.17 | 115.31 | 120.44 | 29.62x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `i128` escala fija manual `bench.blood`) | N/A | N/A | N/A | *No instalado en host; sin literales `Decimal` base-10 nativos* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `i128` escala fija manual `bench.rt`) | N/A | N/A | N/A | *Requiere Linux `x86-64` AVX2; decimales en `AnTT mathlib`, sin literales financieros nativos* |

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, esperado: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.7 (LLVM Nativo `--target native`)** | **6.50** | 5.11 | 13.27 | **1.00x** |
| **VELO v0.7 (WASM/WASI, `div_round HALF_EVEN`)** | **8.30** | 8.09 | 8.76 | 1.28x |
| Bun 1.4.4 (`BigInt HALF_EVEN` manual) | 9.30 | 8.77 | 11.48 | 1.43x |
| Python 3.12 (`decimal.Decimal ROUND_HALF_EVEN`) | 25.96 | 25.27 | 26.16 | 3.99x |
| Node.js v24 (`BigInt HALF_EVEN` manual) | 85.81 | 84.51 | 127.64 | 13.19x |
| Blood / Rattle (solo primitivas tipo C/Rust) | N/A | N/A | N/A | *Sin motor decimal financiero `RoundingMode::HALF_EVEN` nativo en el lenguaje* |

## Benchmark 4 — Suite Poscuántica en VELO Puro (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Checksum SHA3-256 determinista esperado: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`.
100% VELO puro (`std::sha3`, `std::crypto::pqc`, `std::crypto::pqc_dsa`, `std::crypto::aead`) con cero dependencias FFI en C.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.7 Puro (LLVM Nativo `--target native`)** | **13.17** | 11.15 | 14.14 | **1.00x** |
| **VELO v0.7 Puro (WASM/WASI + Wasmtime)** | **27.39** | 27.12 | 28.30 | 2.08x |

## Benchmark 5 — Verificador del Compilador Self-Hosting `veloc` (`veloc v0.7` en VELO puro)

Análisis completo de extremo a extremo (lexer, parser, AST, inferencia de tipos, validación decimal exacta, mutabilidad y análisis de efectos Default-Deny) ejecutado por el compilador `veloc` (`veloc/src/main.velo`). Ambos backends emiten JSON RFC 8259 idéntico bit a bit.

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo` (210 exprs, 20 decimales exactos)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.7 (LLVM Nativo `--target native`)** | **9.71** | 6.03 | 10.29 | **1.00x** |
| **veloc v0.7 (WASM/WASI + Wasmtime)** | **15.68** | 12.05 | 17.64 | 1.61x |

### 5b — Auto-verificación sobre sí mismo (`veloc check veloc/src/checker.velo` — 0 errores)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.7 (LLVM Nativo `--target native`)** | **24.81** | 24.66 | 24.96 | **1.00x** |
| **veloc v0.7 (WASM/WASI + Wasmtime)** | **67.18** | 66.67 | 67.60 | 2.71x |

## Benchmark 6 — Bootstrap *Self-Hosting*: Compilar `veloc/src/main.velo` a `.wasm`

Antes de cronometrar, el runner construye la cadena `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` y un `veloc` LLVM Nativo, y **aborta si no se cumple `veloc2.wasm == veloc3.wasm == salida de veloc LLVM Nativo`** (`965,730 B`, bit a bit). El `veloc1.wasm` de Stage 0 pesa `1,030,502 B`: `veloc` emite de sí mismo un módulo `~6%` más pequeño.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) → `veloc1.wasm` | 303.79 | 298.75 | 309.68 | 1.00x |
| **veloc v0.7 (LLVM Nativo `--target native`)** → `.wasm` | **360.17** | 354.35 | 363.07 | 1.19x |
| **veloc v0.7 (WASM/WASI + Wasmtime)** → `veloc3.wasm` | **871.27** | 865.14 | 876.07 | 2.87x |

---

## Matriz Comparativa y Disponibilidad en Host: VELO vs Blood (`anomalyco/blood`) vs Rattle (`anthropics/rattle`)

Por qué Blood y Rattle figuran como `N/A` en esta estación `arm64 / macOS` y cómo se comparan de forma verificable sus arquitecturas:

| Criterio | **VELO** (`v0.7.0` + `veloc` completo) | **Blood** ([`anomalyco/blood`](https://github.com/anomalyco/blood)) | **Rattle** ([`anthropics/rattle`](https://github.com/anthropics/rattle)) |
|---|---|---|---|
| **Madurez y Estabilidad** | ABI versionada (`VELO_ABI_V0_4`), cero crates Rust externos, `182` pruebas en el workspace (`AT-01..AT-41`) | Pre-alfa temprana (`v0.0.x`), sin compatibilidad garantizada antes de `1.0` | Vista previa experimental de investigación (Anthropic) |
| **Soporte Apple Silicon (`macOS arm64`)** | **Verificado nativamente** (LLVM Nativo + Wasmtime) | Soportado (macOS 15+ arm64 / Linux; no preinstalado aquí) | **No soportado** en repositorio oficial — exige **Linux x86-64 + AVX2**, 16–32 GiB RAM, ~10 GB disco, Bazelisk y bootstrap de ~4–6h |
| **`Decimal` Financiero Nativo (`0.1 + 0.2 == 0.3`)** | **Nativo en compilador/IR/runtime** (128 bits base-10, 6 modos de redondeo, `Money<C>`, cero `Float64`) | No (`i128`/`f64` estándar; escala fija manual con `i128` en `bench.blood`) | Sin literales monetarios nativos (enteros estilo Rust; propiedades matemáticas vía `AnTT mathlib`) |
| **Memoria y Seguridad** | Ownership + borrowing CFG/NLL sin GC obligatorio; perfil explícito `VELO SYSTEMS` `unsafe` | Semántica de valor + ownership léxico sin anotaciones explícitas de lifetimes | Seguridad tipo Rust + pruebas formales dependientes (`requires`/`ensures`/`#[total]`) vía `AnTT` |
| **Efectos y Permisos** | Efectos estáticos *Default Deny* (`E0501`) + permisos en ejecución (`--allow-fs`, `--allow-env`, `--allow-random`) | Efectos tipados (`needs {}` / `fails {}`) verificados en compilación | Diseño abierto en documentación para syscalls/hilos; foco en pruebas formales de código máquina |
| **Criptografía Poscuántica Integrada** | **Sí** (`ML-KEM-768`, `ML-DSA-65`, `ChaCha20-Poly1305`, `SHA-3`, verificada con OpenSSL 3.6.2) | Documentación advierte explícitamente no usar TLS/cripto pre-alfa en producción | Investigación en verificación formal; no enfocado en criptografía poscuántica |
| **Cómo medir en tu equipo** | Incluido en este repositorio | Instalar desde `anomalyco/blood` (`~/.blood/bin/blood`) y volver a ejecutar `python3 benchmarks/run_benchmarks.py` | Ejecutar en un equipo Linux x86-64 AVX2 con `rattle` instalado y lanzar `python3 benchmarks/run_benchmarks.py` |
