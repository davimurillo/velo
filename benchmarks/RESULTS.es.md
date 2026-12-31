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
- **Línea base de arranque Wasmtime:** `6.38 ms` de mediana (`wasmtime run hello.wasm`).
- **Nota sobre decimales exactos:** Toda operación financiera de VELO usa aritmética `Decimal` nativa de 128 bits base 10 (`38` dígitos significativos, cero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`). Las referencias de C y Rust usan **escala fija manual** (`__int128`/`i128` con la escala conocida en compilación), que no comprueba desbordamientos de escala ni alinea escalas dinámicamente.
- **Nota sobre Blood y Rattle:** `benchmarks/run_benchmarks.py` incluye implementaciones de referencia con autodetección para [**Blood**](https://github.com/anomalyco/blood) y [**Rattle**](https://github.com/anthropics/rattle). En este equipo no están instalados y **no se fabrican métricas sintéticas** (`N/A`).

### Qué cambió desde `v0.7.0` (`VELO-SPEC-039`)

- **Motor `Decimal` nativo en línea:** el backend LLVM emite caminos rápidos en línea para `+`, `-`, `*`, comparaciones y `div_round` (operandos que caben en 64 bits) y **versiones especializadas por escala** cuando el compilador infiere la escala de cada operando; cualquier otro caso llama al motor exacto de siempre, por lo que los resultados no cambian. Benchmark 2 (nativo) pasa de `8.34 ms` a `5.54 ms` (C `4.85 ms`, Rust `4.35 ms`); Benchmark 3 de `6.50 ms` a `5.30 ms`; Benchmark 2b (5M operaciones) de `187 ms` y Benchmark 3b (2M cuotas) de `62.8 ms` (ambos medidos con el compilador `v0.7.0` en este equipo) a `16.30 ms` y `14.79 ms` (C `6.32`/`11.04 ms`, Rust `10.01`/`13.09 ms`). **Las filas de 50k/20k operaciones están dentro del ruido del arranque del proceso** (máximos de hasta ~15 ms en todas las implementaciones); la comparación fiable con C y Rust son los Benchmarks 2b/3b.
- **Binarios nativos `~47x` más pequeños y arranque al nivel de C:** el enlazado usa `-dead_strip` (macOS) / `--gc-sections` (Linux) y el runtime nativo ya no arrastra la maquinaria de pánico/*backtrace* de la biblioteca estándar de Rust (salida por `write(2)` directo, `panic = "abort"`, sin índices con pánico en el motor `Decimal` y, en macOS, divisiones de 128 bits de libSystem): `1,569,448 B` → `33,656 B` para el bucle entero; un `hello world` arranca en el mismo tiempo que su equivalente en C (antes `~0.25 ms` más).
- **Nuevas referencias C y Rust** en los Benchmarks 2 y 3, y **Benchmarks 2b/3b escalados** para que el arranque no oculte el coste por operación.
- **Coste de M35 (`VELO-SPEC-038`):** `veloc check` ahora también baja a IR y ejecuta el comprobador de ownership, por lo que el Benchmark 5b sube de `24.81 ms` a `45.88 ms`; el bootstrap nativo (Benchmark 6) sube de `360.17 ms` a `398.78 ms` por el comprobador y sus tablas laterales. Se reporta tal como se midió.
- **Historial:** de `v0.6` a `v0.7.0`, el Benchmark 2 nativo pasó de `22.72 ms` a `8.34 ms` y el Benchmark 3 de `14.90 ms` a `6.50 ms`; `veloc` creció de las Etapas 1–2 Parte 1 (`460,684 B`) al lenguaje completo (`1,030,502 B` en `v0.7.0`).

## Tamaños Binarios y Tiempos de Compilación

| Programa | Tamaño WASM | Compilación WASM | Tamaño Nativo LLVM | Compilación Nativo LLVM |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` | `149.75 ms` | `33,656 B` | `83.80 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` | `8.85 ms` | `34,808 B` | `83.95 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` | `7.63 ms` | `35,024 B` | `88.48 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` | `33.06 ms` | `537,224 B` | `459.80 ms` |
| `veloc/src/main.velo` (`veloc` completo, 17 módulos) | `1,061,476 B` | `336.6 ms` | `1,232,944 B` | `3630.8 ms` |

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, esperado: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 84.03 | 82.85 | 89.24 | 1.00x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **84.51** | 83.51 | 88.15 | 1.01x |
| C (`Apple clang -O3`) | 84.54 | 83.88 | 92.16 | 1.01x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **106.03** | 104.31 | 110.08 | 1.26x |
| Bun 1.4.4 (JSC JIT) | 697.74 | 691.75 | 710.66 | 8.30x |
| Python 3.12 (CPython) | 1640.93 | 1615.39 | 1687.30 | 19.53x |
| Node.js v24 (V8 JIT) | 3020.36 | 2990.54 | 3293.55 | 35.94x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *No instalado en este equipo (soporta macOS arm64 mediante instalación opcional)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Incompatible con macOS `arm64` (exige Linux `x86-64` con AVX2)* |

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, esperado: `14755605.0000`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`, `i128` escala fija manual) | 4.35 | 3.69 | 14.68 | 1.00x |
| C (`-O3`, `__int128` escala fija manual) | 4.85 | 3.73 | 14.93 | 1.12x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **5.54** | 3.79 | 10.57 | 1.27x |
| **VELO v0.8.0-dev (WASM/WASI, Decimal nativo 128b)** | **8.50** | 7.37 | 12.58 | 1.96x |
| Bun 1.4.4 (BigInt escala fija manual) | 10.74 | 10.15 | 11.41 | 2.47x |
| Python 3.12 (decimal.Decimal C libmpdec) | 31.28 | 30.73 | 68.90 | 7.20x |
| Node.js v24 (BigInt escala fija manual) | 120.24 | 87.91 | 131.67 | 27.66x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `i128` escala fija manual `bench.blood`) | N/A | N/A | N/A | *No instalado en host; sin literales `Decimal` base-10 nativos* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `i128` escala fija manual `bench.rt`) | N/A | N/A | N/A | *Requiere Linux `x86-64` AVX2; decimales en `AnTT mathlib`, sin literales financieros nativos* |

## Benchmark 2b — Contabilidad Decimal Escalada (5,000,000 tx)

Mismo programa con `n = 5,000,000`. Con la escala fija conocida en compilación, `clang -O3` reduce el bucle de C casi por completo (su tiempo es prácticamente el arranque del proceso); VELO conserva escala dinámica y exactitud verificada en cada operación.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | 6.32 | 3.50 | 8.39 | 1.00x |
| Rust (`rustc -O`, `i128` escala fija manual) | 10.01 | 7.34 | 14.74 | 1.58x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **16.30** | 15.74 | 25.97 | 2.58x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **198.07** | 196.13 | 202.35 | 31.32x |

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, esperado: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` HALF_EVEN manual) | 3.47 | 3.06 | 5.92 | 1.00x |
| Rust (`rustc -O`, `i128` HALF_EVEN manual) | 5.17 | 4.02 | 18.05 | 1.49x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **5.30** | 3.84 | 13.21 | 1.53x |
| **VELO v0.8.0-dev (WASM/WASI, div_round HALF_EVEN)** | **8.51** | 7.46 | 10.66 | 2.45x |
| Bun 1.4.4 (BigInt HALF_EVEN manual) | 9.97 | 9.45 | 10.52 | 2.87x |
| Python 3.12 (decimal.Decimal ROUND_HALF_EVEN) | 26.15 | 25.90 | 27.50 | 7.53x |
| Node.js v24 (BigInt HALF_EVEN manual) | 87.53 | 82.72 | 108.24 | 25.21x |
| Blood / Rattle (solo primitivas tipo C/Rust) | N/A | N/A | N/A | *Sin motor decimal financiero `RoundingMode::HALF_EVEN` nativo en el lenguaje* |

## Benchmark 3b — Redondeo `HALF_EVEN` Escalado (2,000,000 cuotas)

`div_round` tiene camino rápido en línea (división de 64/128 bits en registros y los 6 modos de redondeo); los casos fuera de rango siguen en el motor exacto.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` HALF_EVEN manual) | 11.04 | 7.66 | 13.31 | 1.00x |
| Rust (`rustc -O`, `i128` HALF_EVEN manual) | 13.09 | 10.25 | 21.34 | 1.19x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **14.79** | 12.27 | 18.39 | 1.34x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **83.76** | 82.79 | 86.48 | 7.59x |

## Benchmark 4 — Suite Poscuántica en VELO Puro (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Checksum SHA3-256 determinista esperado: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`. 100% VELO puro con cero dependencias FFI en C. Sin referencia en C/Rust todavía.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev Puro (LLVM Nativo `--target native`)** | **11.11** | 9.70 | 14.61 | 1.00x |
| **VELO v0.8.0-dev Puro (WASM/WASI + Wasmtime)** | **28.90** | 27.15 | 36.58 | 2.60x |

## Benchmark 5 — Verificador del Compilador Self-Hosting `veloc`

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo`

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) check sample** | **6.14** | 5.41 | 14.00 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check sample** | **14.44** | 13.50 | 19.86 | 2.35x |

### 5b — Auto-verificación sobre sí mismo (`veloc check veloc/src/checker.velo` — 0 errores, incluye ownership)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) check checker.velo** | **45.88** | 45.46 | 46.76 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check checker.velo** | **133.07** | 130.27 | 135.32 | 2.90x |

## Benchmark 6 — Bootstrap *Self-Hosting*: Compilar `veloc/src/main.velo` a `.wasm`

Antes de cronometrar, el runner construye la cadena `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` y un `veloc` LLVM Nativo, y **aborta si no se cumple `veloc2.wasm == veloc3.wasm == salida de veloc LLVM Nativo`** (`993,145 B`, bit a bit). El `veloc1.wasm` de Stage 0 pesa `1,061,476 B`.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) -> veloc1.wasm | 342.71 | 332.27 | 372.00 | 1.00x |
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) -> .wasm** | **398.78** | 394.07 | 411.17 | 1.16x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) -> veloc3.wasm** | **978.49** | 964.08 | 1014.53 | 2.86x |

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
