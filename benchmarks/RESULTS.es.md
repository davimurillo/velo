# Benchmarks Reproducibles de VELO `v0.8.0-dev` (rama `feature/VELO-08`; base `v0.7.0`)

*Idioma: [English](./RESULTS.md) | Español*

Todos los resultados siguientes son reproducibles directamente desde este repositorio mediante:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon), `wasmtime 52.0.1`.
- **Metodología:** 1 ejecución de calentamiento + **11** ejecuciones cronometradas de extremo a extremo por fila (mínimo, mediana y máximo en milisegundos; `v0.7.0` usaba 5). Cada fila verifica su salida exacta esperada antes de cronometrarse. Las filas de pocos milisegundos están dominadas por el arranque del proceso (~3 ms en un binario nativo mínimo) y tienen máximos ruidosos: la mediana es la cifra de referencia.
- **Línea base de arranque Wasmtime:** `5.46 ms` de mediana (`wasmtime run hello.wasm`).
- **Nota sobre decimales exactos:** Toda operación financiera de VELO usa aritmética `Decimal` nativa de 128 bits base 10 (`38` dígitos significativos, cero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`). Las referencias de C y Rust usan **escala fija manual** (`__int128`/`i128` con la escala conocida en compilación), que no comprueba desbordamientos de escala ni alinea escalas dinámicamente.
- **Nota sobre Blood y Rattle:** `benchmarks/run_benchmarks.py` incluye implementaciones de referencia con autodetección para [**Blood**](https://github.com/anomalyco/blood) y [**Rattle**](https://github.com/anthropics/rattle). En este equipo no están instalados y **no se fabrican métricas sintéticas** (`N/A`).

### Qué cambió desde `v0.7.0` (`VELO-SPEC-039`)

- **Motor `Decimal` nativo en línea:** el backend LLVM emite caminos rápidos en línea para `+`, `-`, `*` y comparaciones (operandos que caben en 64 bits) y **versiones especializadas por escala** cuando el compilador infiere la escala de cada operando; cualquier otro caso llama al motor exacto de siempre, por lo que los resultados no cambian. Benchmark 2 (nativo) pasa de `8.34 ms` a `4.53 ms` (C `3.62 ms`, Rust `3.72 ms`); Benchmark 3 de `6.50 ms` a `4.97 ms`; Benchmark 2b (5M operaciones) de `187 ms` (medido con `v0.7.0` en este equipo) a `15.46 ms` (`12x`).
- **Binarios nativos `~3.3x` más pequeños:** el enlazado usa `-dead_strip` (macOS) / `--gc-sections` (Linux): `1,569,448 B` → `469,080 B` para el bucle entero.
- **Nuevas referencias C y Rust** en los Benchmarks 2 y 3, y **Benchmarks 2b/3b escalados** para que el arranque no oculte el coste por operación.
- **Coste de M35 (`VELO-SPEC-038`):** `veloc check` ahora también baja a IR y ejecuta el comprobador de ownership, por lo que el Benchmark 5b sube de `24.81 ms` a `45.42 ms`; el bootstrap nativo (Benchmark 6) sube de `360.17 ms` a `390.73 ms` por el comprobador y sus tablas laterales. Se reporta tal como se midió.
- **Historial:** de `v0.6` a `v0.7.0`, el Benchmark 2 nativo pasó de `22.72 ms` a `8.34 ms` y el Benchmark 3 de `14.90 ms` a `6.50 ms`; `veloc` creció de las Etapas 1–2 Parte 1 (`460,684 B`) al lenguaje completo (`1,030,502 B` en `v0.7.0`).

## Tamaños Binarios y Tiempos de Compilación

| Programa | Tamaño WASM | Compilación WASM | Tamaño Nativo LLVM | Compilación Nativo LLVM |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` | `147.93 ms` | `469,080 B` | `75.06 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` | `6.26 ms` | `491,496 B` | `77.16 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` | `6.20 ms` | `492,096 B` | `72.87 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` | `29.17 ms` | `547,640 B` | `433.79 ms` |
| `veloc/src/main.velo` (`veloc` completo, 17 módulos) | `1,061,476 B` | `319.2 ms` | `1,257,088 B` | `3408.9 ms` |

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, esperado: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 79.18 | 78.49 | 80.81 | 1.00x |
| C (`Apple clang -O3`) | 79.36 | 78.72 | 81.64 | 1.00x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **80.84** | 78.42 | 82.73 | 1.02x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **98.91** | 97.73 | 100.65 | 1.25x |
| Bun 1.4.4 (JSC JIT) | 654.71 | 651.59 | 672.19 | 8.27x |
| Python 3.12 (CPython) | 1574.42 | 1566.84 | 1605.26 | 19.88x |
| Node.js v24 (V8 JIT) | 2905.84 | 2894.92 | 2961.70 | 36.70x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *No instalado en este equipo (soporta macOS arm64 mediante instalación opcional)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Incompatible con macOS `arm64` (exige Linux `x86-64` con AVX2)* |

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, esperado: `14755605.0000`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | 3.62 | 2.90 | 14.71 | 1.00x |
| Rust (`rustc -O`, `i128` escala fija manual) | 3.72 | 3.44 | 14.32 | 1.03x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **4.53** | 3.61 | 12.89 | 1.25x |
| **VELO v0.8.0-dev (WASM/WASI, Decimal nativo 128b)** | **8.85** | 7.16 | 10.52 | 2.45x |
| Bun 1.4.4 (BigInt escala fija manual) | 9.89 | 9.34 | 11.06 | 2.73x |
| Python 3.12 (decimal.Decimal C libmpdec) | 26.18 | 25.98 | 26.71 | 7.24x |
| Node.js v24 (BigInt escala fija manual) | 115.23 | 112.27 | 157.26 | 31.84x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `i128` escala fija manual `bench.blood`) | N/A | N/A | N/A | *No instalado en host; sin literales `Decimal` base-10 nativos* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `i128` escala fija manual `bench.rt`) | N/A | N/A | N/A | *Requiere Linux `x86-64` AVX2; decimales en `AnTT mathlib`, sin literales financieros nativos* |

## Benchmark 2b — Contabilidad Decimal Escalada (5,000,000 tx)

Mismo programa con `n = 5,000,000`. Con la escala fija conocida en compilación, `clang -O3` reduce el bucle de C casi por completo (su tiempo es prácticamente el arranque del proceso); VELO conserva escala dinámica y exactitud verificada en cada operación.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | 3.76 | 2.74 | 12.25 | 1.00x |
| Rust (`rustc -O`, `i128` escala fija manual) | 8.07 | 7.77 | 19.43 | 2.14x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **15.46** | 15.20 | 25.28 | 4.11x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **195.96** | 193.68 | 207.44 | 52.10x |

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, esperado: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` HALF_EVEN manual) | 3.25 | 3.01 | 4.62 | 1.00x |
| Rust (`rustc -O`, `i128` HALF_EVEN manual) | 3.85 | 3.37 | 14.04 | 1.18x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **4.97** | 3.96 | 11.29 | 1.53x |
| **VELO v0.8.0-dev (WASM/WASI, div_round HALF_EVEN)** | **8.20** | 6.72 | 8.74 | 2.53x |
| Bun 1.4.4 (BigInt HALF_EVEN manual) | 8.79 | 8.57 | 9.53 | 2.71x |
| Python 3.12 (decimal.Decimal ROUND_HALF_EVEN) | 25.37 | 24.90 | 25.94 | 7.81x |
| Node.js v24 (BigInt HALF_EVEN manual) | 82.38 | 79.77 | 84.51 | 25.38x |
| Blood / Rattle (solo primitivas tipo C/Rust) | N/A | N/A | N/A | *Sin motor decimal financiero `RoundingMode::HALF_EVEN` nativo en el lenguaje* |

## Benchmark 3b — Redondeo `HALF_EVEN` Escalado (2,000,000 cuotas)

`div_round` todavía es una llamada al runtime en cada cuota (sin camino rápido en línea); es la siguiente optimización planificada.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` HALF_EVEN manual) | 8.24 | 7.32 | 11.32 | 1.00x |
| Rust (`rustc -O`, `i128` HALF_EVEN manual) | 10.75 | 9.66 | 15.39 | 1.30x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **32.67** | 32.02 | 38.36 | 3.96x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **81.40** | 80.91 | 81.69 | 9.87x |

## Benchmark 4 — Suite Poscuántica en VELO Puro (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Checksum SHA3-256 determinista esperado: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`. 100% VELO puro con cero dependencias FFI en C. Sin referencia en C/Rust todavía.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev Puro (LLVM Nativo `--target native`)** | **10.24** | 8.63 | 15.53 | 1.00x |
| **VELO v0.8.0-dev Puro (WASM/WASI + Wasmtime)** | **27.61** | 26.78 | 28.62 | 2.70x |

## Benchmark 5 — Verificador del Compilador Self-Hosting `veloc`

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo`

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) check sample** | **5.37** | 5.14 | 9.45 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check sample** | **14.43** | 13.78 | 17.52 | 2.69x |

### 5b — Auto-verificación sobre sí mismo (`veloc check veloc/src/checker.velo` — 0 errores, incluye ownership)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) check checker.velo** | **45.42** | 44.96 | 46.05 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check checker.velo** | **130.81** | 129.88 | 134.65 | 2.88x |

## Benchmark 6 — Bootstrap *Self-Hosting*: Compilar `veloc/src/main.velo` a `.wasm`

Antes de cronometrar, el runner construye la cadena `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` y un `veloc` LLVM Nativo, y **aborta si no se cumple `veloc2.wasm == veloc3.wasm == salida de veloc LLVM Nativo`** (`993,145 B`, bit a bit). El `veloc1.wasm` de Stage 0 pesa `1,061,476 B`.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) -> veloc1.wasm | 320.15 | 313.31 | 330.07 | 1.00x |
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) -> .wasm** | **390.73** | 388.69 | 396.47 | 1.22x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) -> veloc3.wasm** | **963.24** | 960.87 | 983.43 | 3.01x |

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
