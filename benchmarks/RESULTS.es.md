# Benchmarks Reproducibles de VELO `v0.8.0-dev` (rama `feature/VELO-08`; base `v0.7.0`)

*Idioma: [English](./RESULTS.md) | Español*

Todos los resultados siguientes son reproducibles directamente desde este repositorio mediante:

```bash
cargo build --release --bin velo
cargo build --release -p velo-rt-ffi
python3 benchmarks/run_benchmarks.py
```

- **Host:** `arm64 / macOS` (Apple Silicon), `wasmtime 52.0.1`.
- **Metodología:** 1 ejecución de calentamiento + **11** ejecuciones cronometradas de extremo a extremo por fila (mínimo, mediana y máximo en milisegundos; `v0.7.0` usaba 5). Las filas de cada tabla se ejecutan **intercaladas por rondas**, así la carga de fondo del equipo afecta por igual a todas las implementaciones. Cada fila verifica su salida exacta esperada antes de cronometrarse. Las filas de pocos milisegundos están dominadas por el arranque del proceso (~3 ms en un binario nativo mínimo) y tienen máximos ruidosos: la mediana es la cifra de referencia.
- **Línea base de arranque Wasmtime:** `7.09 ms` de mediana (`wasmtime run hello.wasm`).
- **Nota sobre decimales exactos:** Toda operación financiera de VELO usa aritmética `Decimal` nativa de 128 bits base 10 (`38` dígitos significativos, cero `Float64`, `RoundingMode::HALF_EVEN` / `HALF_UP`). Las referencias de C y Rust usan **escala fija manual** (`__int128`/`i128` con la escala conocida en compilación), que no comprueba desbordamientos de escala ni alinea escalas dinámicamente.
- **Nota sobre Blood y Rattle:** `benchmarks/run_benchmarks.py` incluye implementaciones de referencia con autodetección para [**Blood**](https://github.com/anomalyco/blood) y [**Rattle**](https://github.com/anthropics/rattle). En este equipo no están instalados y **no se fabrican métricas sintéticas** (`N/A`).

### Qué cambió desde `v0.7.0` (`VELO-SPEC-039`)

- **Motor `Decimal` nativo en línea:** el backend LLVM emite caminos rápidos en línea para `+`, `-`, `*`, comparaciones y `div_round` (operandos que caben en 64 bits) y **versiones especializadas por escala** cuando el compilador infiere la escala de cada operando (en `div_round` con escala objetivo constante, el desplazamiento es constante y LLVM convierte la división entre constante en multiplicaciones); cualquier otro caso llama al motor exacto de siempre, por lo que los resultados no cambian. Benchmark 2 (nativo) pasa de `8.34 ms` a `2.90 ms` (C `3.81 ms`, Rust `3.22 ms`); Benchmark 3 de `6.50 ms` a `2.96 ms`; Benchmark 2b (5M operaciones) de `187 ms` y Benchmark 3b (2M cuotas) de `62.8 ms` (ambos medidos con el compilador `v0.7.0` en este equipo) a `7.71 ms` y `7.75 ms` (C `3.50`/`8.62 ms`, Rust `6.06`/`10.75 ms`). **En las filas de 50k/20k operaciones domina el arranque del proceso** (~3 ms); la comparación fiable con C y Rust son los Benchmarks 2b/3b.
- **Binarios nativos `~47x` más pequeños y arranque al nivel de C:** el enlazado usa `-dead_strip` (macOS) / `--gc-sections` (Linux) y el runtime nativo ya no arrastra la maquinaria de pánico/*backtrace* de la biblioteca estándar de Rust (salida por `write(2)` directo, `panic = "abort"`, sin índices con pánico en el motor `Decimal` y, en macOS, divisiones de 128 bits de libSystem): `1,569,448 B` → `33,656 B` para el bucle entero; un `hello world` arranca en el mismo tiempo que su equivalente en C (antes `~0.25 ms` más).
- **`Decimal` desempaquetado con desoptimización:** las funciones con aritmética `Decimal` de escala inferida se compilan en dos copias. En la copia rápida esos valores son enteros `i128` en su escala fija, con una comprobación de rango por operación, y LLVM optimiza el bucle como aritmética entera. Si un valor se acerca al límite de 38 dígitos, la ejecución pasa a la copia genérica y repite la operación con el motor exacto, así que los resultados no cambian. Benchmark 2b: `15.06 ms` → `7.71 ms`.
- **Acceso a `Vec` y slices en línea:** cada lectura o escritura de un elemento era una llamada al runtime; ahora el compilador la emite en línea con la misma comprobación de límites (`status 9` fuera de rango). Suite poscuántica nativa: `8.91 ms` → `5.94 ms` (OpenSSL `6.28 ms`); `veloc` nativo comprueba `checker.velo` en `43.11 ms` (antes `56.29 ms`).
- **Nuevas referencias C y Rust** en los Benchmarks 2 y 3, y **Benchmarks 2b/3b escalados** para que el arranque no oculte el coste por operación.
- **Referencia en C para la suite poscuántica (Benchmark 4):** OpenSSL produce el mismo checksum que VELO; VELO nativo `5.94 ms` frente a C/OpenSSL `6.28 ms`.
- **Coste de M35 (`VELO-SPEC-038`):** `veloc check` ahora también baja a IR y ejecuta el comprobador de ownership. Con `v0.7.0` el Benchmark 5b medía `24.81 ms` y el bootstrap nativo (Benchmark 6) `360.17 ms`; tras M35 subieron a `56.29 ms` y `440.79 ms`, y el acceso en línea los dejó en `43.11 ms` y `347.57 ms`.
- **Historial:** de `v0.6` a `v0.7.0`, el Benchmark 2 nativo pasó de `22.72 ms` a `8.34 ms` y el Benchmark 3 de `14.90 ms` a `6.50 ms`; `veloc` creció de las Etapas 1–2 Parte 1 (`460,684 B`) al lenguaje completo (`1,030,502 B` en `v0.7.0`).

## Actualización `v0.9.0-dev` — `Decimal` desempaquetado en WASM (`VELO-SPEC-041`)

| Benchmark (WASM/WASI) | Operaciones | `v0.8.0` | `v0.9.0-dev` | Memoria máxima |
|---|---:|---:|---:|---:|
| 2b | 5,000,000 tx | 195.20 ms | **22.82 ms** | 489 MB → 9 MB |
| 3b | 2,000,000 | 82.29 ms | **12.64 ms** | 185 MB → 9 MB |
| 2 | 50,000 tx | 8.45 ms | **6.58 ms** | — |
| 3 | 20,000 | 7.11 ms | **5.91 ms** | — |

Medianas de 11 ejecuciones intercaladas en el mismo equipo, con el arranque de Wasmtime incluido (`7.09 ms` en la medición de `v0.8.0`, `5.72 ms` en esta), que domina las filas de 50k/20k. La memoria máxima es la del proceso `wasmtime` completo. Un bucle contable de 30.000.000 de iteraciones, que antes agotaba la memoria del módulo y abortaba, termina ahora en `~0.11 s`. En la misma medición VELO nativo tardó `7.78 ms` (2b) y `7.32 ms` (3b). Las tablas siguientes son la medición publicada de `v0.8.0`.

## Tamaños Binarios y Tiempos de Compilación

| Programa | Tamaño WASM | Compilación WASM | Tamaño Nativo LLVM | Compilación Nativo LLVM |
|---|---:|---:|---:|---:|
| `benchmarks/int_loop/bench.velo` | `10,616 B` | `155.37 ms` | `33,656 B` | `69.71 ms` |
| `benchmarks/decimal_ledger/bench.velo` | `10,646 B` | `8.87 ms` | `34,744 B` | `83.10 ms` |
| `benchmarks/decimal_rounding/bench.velo` | `10,657 B` | `9.10 ms` | `34,976 B` | `80.22 ms` |
| `benchmarks/pqc_suite/bench.velo` | `162,097 B` | `33.09 ms` | `553,672 B` | `659.18 ms` |
| `veloc/src/main.velo` (`veloc` completo, 17 módulos) | `1,144,677 B` | `353.1 ms` | `1,767,568 B` | `6250.5 ms` |

## Benchmark 1 — Bucle Entero `Int64` (20,000,000 iteraciones, esperado: `33648008`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Rust (`rustc -O`) | 80.33 | 79.30 | 84.59 | 1.00x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **80.87** | 78.98 | 85.21 | 1.01x |
| C (`Apple clang -O3`) | 82.66 | 80.58 | 127.66 | 1.03x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **103.58** | 102.71 | 105.84 | 1.29x |
| Bun 1.4.4 (JSC JIT) | 679.21 | 673.32 | 726.23 | 8.45x |
| Python 3.12 (CPython) | 1584.27 | 1575.40 | 1604.04 | 19.72x |
| Node.js v24 (V8 JIT) | 2913.63 | 2889.71 | 2990.05 | 36.27x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `benchmarks/int_loop/bench.blood`) | N/A | N/A | N/A | *No instalado en este equipo (soporta macOS arm64 mediante instalación opcional)* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `benchmarks/int_loop/bench.rt`) | N/A | N/A | N/A | *Incompatible con macOS `arm64` (exige Linux `x86-64` con AVX2)* |

## Benchmark 2 — Contabilidad Decimal Financiera Exacta (50,000 tx, esperado: `14755605.0000`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **2.90** | 2.43 | 4.14 | 1.00x |
| Rust (`rustc -O`, `i128` escala fija manual) | 3.22 | 2.81 | 5.08 | 1.11x |
| C (`-O3`, `__int128` escala fija manual) | 3.81 | 3.38 | 5.66 | 1.31x |
| **VELO v0.8.0-dev (WASM/WASI, Decimal nativo 128b)** | **8.45** | 7.95 | 9.60 | 2.91x |
| Bun 1.4.4 (BigInt escala fija manual) | 11.07 | 10.83 | 11.62 | 3.82x |
| Python 3.12 (decimal.Decimal C libmpdec) | 27.56 | 26.90 | 37.53 | 9.50x |
| Node.js v24 (BigInt escala fija manual) | 116.93 | 113.86 | 121.72 | 40.32x |
| Blood ([`anomalyco/blood`](https://github.com/anomalyco/blood), `i128` escala fija manual `bench.blood`) | N/A | N/A | N/A | *No instalado en host; sin literales `Decimal` base-10 nativos* |
| Rattle ([`anthropics/rattle`](https://github.com/anthropics/rattle), `i128` escala fija manual `bench.rt`) | N/A | N/A | N/A | *Requiere Linux `x86-64` AVX2; decimales en `AnTT mathlib`, sin literales financieros nativos* |

## Benchmark 2b — Contabilidad Decimal Escalada (5,000,000 tx)

Mismo programa con `n = 5,000,000`. Con la escala fija conocida en compilación, `clang -O3` reduce el bucle de C casi por completo (su tiempo es prácticamente el arranque del proceso); VELO conserva escala dinámica y exactitud verificada en cada operación.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| C (`-O3`, `__int128` escala fija manual) | 3.50 | 3.32 | 4.63 | 1.00x |
| Rust (`rustc -O`, `i128` escala fija manual) | 6.06 | 5.93 | 7.24 | 1.73x |
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **7.71** | 7.31 | 8.91 | 2.20x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **195.20** | 192.67 | 202.16 | 55.75x |

## Benchmark 3 — División Exacta `/ 3` con Redondeo Bancario `HALF_EVEN` (20,000 cuotas, esperado: `4733100.00`)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **2.96** | 2.48 | 4.32 | 1.00x |
| Rust (`rustc -O`, `i128` HALF_EVEN manual) | 3.46 | 2.97 | 5.55 | 1.17x |
| C (`-O3`, `__int128` HALF_EVEN manual) | 3.68 | 3.21 | 5.23 | 1.24x |
| **VELO v0.8.0-dev (WASM/WASI, div_round HALF_EVEN)** | **7.11** | 6.47 | 7.46 | 2.40x |
| Bun 1.4.4 (BigInt HALF_EVEN manual) | 10.40 | 10.02 | 10.78 | 3.51x |
| Python 3.12 (decimal.Decimal ROUND_HALF_EVEN) | 26.35 | 25.55 | 26.63 | 8.89x |
| Node.js v24 (BigInt HALF_EVEN manual) | 84.18 | 83.13 | 87.79 | 28.41x |
| Blood / Rattle (solo primitivas tipo C/Rust) | N/A | N/A | N/A | *Sin motor decimal financiero `RoundingMode::HALF_EVEN` nativo en el lenguaje* |

## Benchmark 3b — Redondeo `HALF_EVEN` Escalado (2,000,000 cuotas)

`div_round` tiene camino rápido en línea (división de 64/128 bits en registros y los 6 modos de redondeo); los casos fuera de rango siguen en el motor exacto.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev (LLVM Nativo `--target native`)** | **7.75** | 7.31 | 9.95 | 1.00x |
| C (`-O3`, `__int128` HALF_EVEN manual) | 8.62 | 8.32 | 9.56 | 1.11x |
| Rust (`rustc -O`, `i128` HALF_EVEN manual) | 10.75 | 10.43 | 13.72 | 1.39x |
| **VELO v0.8.0-dev (WASM/WASI + Wasmtime)** | **82.29** | 81.00 | 83.83 | 10.62x |

## Benchmark 4 — Suite Poscuántica en VELO Puro (`ML-KEM-768 + AEAD 1KB + ML-DSA-65`)

Checksum SHA3-256 determinista esperado: `09294e7988c783a4b429867b7a1e47312b4167da8f7b452b2fc0acde465ba485`. La versión VELO es 100% VELO puro, sin dependencias FFI en C. La referencia en C (`benchmarks/pqc_suite/bench_openssl.c`) ejecuta la misma suite determinista con OpenSSL (implementación de producción con rutinas optimizadas en ensamblador) y produce **el mismo checksum**, lo que valida de forma cruzada el `VPQ\x01`, el texto cifrado ML-KEM-768 y la firma ML-DSA-65 de VELO contra OpenSSL. Ambos tiempos incluyen el arranque del proceso (~2.3–2.5 ms) y el de OpenSSL incluye además la carga de sus *providers*.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **VELO v0.8.0-dev Puro (LLVM Nativo `--target native`)** | **5.94** | 5.67 | 27.02 | 1.00x |
| C (`-O3`, OpenSSL 3.6.2 libcrypto estática) | 6.28 | 5.26 | 8.75 | 1.06x |
| **VELO v0.8.0-dev Puro (WASM/WASI + Wasmtime)** | **27.70** | 27.37 | 50.29 | 4.67x |

## Benchmark 5 — Verificador del Compilador Self-Hosting `veloc`

### 5a — `veloc check benchmarks/veloc_self_parse/bench_sample.velo`

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) check sample** | **4.35** | 4.00 | 6.62 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check sample** | **14.45** | 13.99 | 19.48 | 3.32x |

### 5b — Auto-verificación sobre sí mismo (`veloc check veloc/src/checker.velo` — 0 errores, incluye ownership)

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) check checker.velo** | **43.11** | 42.84 | 43.90 | 1.00x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) check checker.velo** | **161.63** | 159.74 | 164.51 | 3.75x |

## Benchmark 6 — Bootstrap *Self-Hosting*: Compilar `veloc/src/main.velo` a `.wasm`

Antes de cronometrar, el runner construye la cadena `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` y un `veloc` LLVM Nativo, y **aborta si no se cumple `veloc2.wasm == veloc3.wasm == salida de veloc LLVM Nativo`** (`1,073,922 B`, bit a bit). El `veloc1.wasm` de Stage 0 pesa `1,144,677 B`.

| Implementación | Mediana (ms) | Mín (ms) | Máx (ms) | Relativo al más rápido |
|---|---:|---:|---:|---:|
| Stage 0 (Rust `velo build`) -> veloc1.wasm | 341.84 | 333.96 | 367.26 | 1.00x |
| **veloc v0.8.0-dev (LLVM Nativo `--target native`) -> .wasm** | **347.57** | 343.50 | 355.84 | 1.02x |
| **veloc v0.8.0-dev (WASM/WASI + Wasmtime) -> veloc3.wasm** | **1060.95** | 1047.35 | 1108.79 | 3.10x |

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
